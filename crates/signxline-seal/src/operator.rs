//! An operator's own certificate and key, in place of those that signxline makes.

use der::Decode;
use p12_keystore::Pkcs12Archive;
use p256::pkcs8::EncodePrivateKey;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use time::OffsetDateTime;
use x509_cert::Certificate;
use x509_cert::ext::pkix::{KeyUsage, KeyUsages};
use zeroize::Zeroizing;

use crate::{PrivateKey, SealIdentity};

/// Why an operator's certificate can't be used. None of these shows anything of the files.
#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum OperatorError {
    #[error("there is no certificate that can be read")]
    NoCertificate,
    #[error("there is no private key that can be read, or it has a password")]
    NoKey,
    #[error("the PKCS#12 file can't be opened: it is damaged or has another password")]
    Pkcs12,
    #[error("the PKCS#12 file has {0} private keys and needs exactly one")]
    KeyCount(usize),
    #[error("the private key is an RSA key; it needs to be ECDSA P-256 or P-384")]
    Rsa,
    #[error("the private key is not an ECDSA key on P-256 or P-384")]
    WrongKind,
    #[error("the private key doesn't belong to the certificate")]
    Mismatch,
    #[error(
        "the certificate is not for signing: its key usage has neither digitalSignature nor nonRepudiation"
    )]
    NotForSigning,
    #[error("the certificate is valid only from {}", crate::keys::shown(*.0))]
    NotYetValid(OffsetDateTime),
    #[error("the certificate expired at {}", crate::keys::shown(*.0))]
    Expired(OffsetDateTime),
}

impl SealIdentity {
    /// Reads a certificate, perhaps with the authorities above it, and its key from PEM.
    pub fn from_pem(certificates: &[u8], key: &[u8]) -> Result<SealIdentity, OperatorError> {
        let certificates: Result<Vec<_>, _> =
            CertificateDer::pem_slice_iter(certificates).collect();
        let certificates = certificates.map_err(|_| OperatorError::NoCertificate)?;
        let key = PrivateKeyDer::from_pem_slice(key).map_err(|_| OperatorError::NoKey)?;
        let key = match &key {
            PrivateKeyDer::Pkcs1(_) => return Err(OperatorError::Rsa),
            PrivateKeyDer::Sec1(key) => from_sec1(key.secret_sec1_der())?,
            PrivateKeyDer::Pkcs8(key) => from_pkcs8(key.secret_pkcs8_der())?,
            _ => return Err(OperatorError::WrongKind),
        };
        let certificates = certificates.iter().map(|c| c.to_vec()).collect();
        SealIdentity::of_operator(key, certificates)
    }

    /// Reads a certificate, perhaps with the authorities above it, and its key from a PKCS#12
    /// file.
    pub fn from_pkcs12(file: &[u8], password: &str) -> Result<SealIdentity, OperatorError> {
        let archive =
            Pkcs12Archive::from_pkcs12(file, password).map_err(|_| OperatorError::Pkcs12)?;
        let [key] = archive.keys.as_slice() else {
            return Err(OperatorError::KeyCount(archive.keys.len()));
        };
        let key = from_pkcs8(key.key.as_der())?;
        let certificates = archive.certs.iter().map(|c| c.cert.as_der().to_vec());
        SealIdentity::of_operator(key, certificates.collect())
    }

    fn of_operator(
        key: PrivateKey,
        certificates: Vec<Vec<u8>>,
    ) -> Result<SealIdentity, OperatorError> {
        let parsed: Result<Vec<_>, _> = certificates
            .iter()
            .map(|der| Certificate::from_der(der))
            .collect();
        let parsed = parsed.map_err(|_| OperatorError::NoCertificate)?;
        if parsed.is_empty() {
            return Err(OperatorError::NoCertificate);
        }
        let own = parsed
            .iter()
            .position(|c| key.matches(c))
            .ok_or(OperatorError::Mismatch)?;
        let leaf = parsed[own].tbs_certificate();
        match leaf.get_extension::<KeyUsage>() {
            // Without the extension every use is allowed (RFC 5280 section 4.2.1.3).
            Ok(None) => {}
            Ok(Some((_, usage)))
                if usage.0.contains(KeyUsages::DigitalSignature)
                    || usage.0.contains(KeyUsages::NonRepudiation) => {}
            _ => return Err(OperatorError::NotForSigning),
        }
        let time = |t: x509_cert::time::Time| OffsetDateTime::UNIX_EPOCH + t.to_unix_duration();
        let validity = leaf.validity();
        let (not_before, not_after) = (time(validity.not_before), time(validity.not_after));
        // The authorities above it, without the root: whoever checks a signature has that one
        // or doesn't trust it.
        let mut path = vec![own];
        while let Some(next) = parsed.iter().enumerate().position(|(i, c)| {
            let (above, below) = (
                c.tbs_certificate(),
                parsed[path[path.len() - 1]].tbs_certificate(),
            );
            above.subject() == below.issuer()
                && above.subject() != above.issuer()
                && !path.contains(&i)
        }) {
            path.push(next);
        }
        let chain = path.iter().map(|&i| certificates[i].clone()).collect();
        Ok(SealIdentity {
            id: None,
            key,
            chain,
            not_before,
            not_after,
        })
    }

    /// Checks an operator's certificate against the clock.
    pub fn check_validity(&self, now: OffsetDateTime) -> Result<(), OperatorError> {
        if now < self.not_before {
            Err(OperatorError::NotYetValid(self.not_before))
        } else if now > self.not_after {
            Err(OperatorError::Expired(self.not_after))
        } else {
            Ok(())
        }
    }
}

fn from_pkcs8(der: &[u8]) -> Result<PrivateKey, OperatorError> {
    PrivateKey::from_pkcs8_der(der).map_err(|_| {
        let info = p256::pkcs8::PrivateKeyInfoRef::try_from(der);
        match info.map(|info| info.algorithm.oid) {
            Ok(const_oid::db::rfc5912::RSA_ENCRYPTION) => OperatorError::Rsa,
            _ => OperatorError::WrongKind,
        }
    })
}

/// Reads the older format, `EC PRIVATE KEY`.
fn from_sec1(der: &[u8]) -> Result<PrivateKey, OperatorError> {
    let pkcs8 = p256::SecretKey::from_sec1_der(der)
        .map(|key| key.to_pkcs8_der())
        .or_else(|_| p384::SecretKey::from_sec1_der(der).map(|key| key.to_pkcs8_der()))
        .map_err(|_| OperatorError::WrongKind)?
        .map_err(|_| OperatorError::WrongKind)?;
    from_pkcs8(&Zeroizing::new(pkcs8.as_bytes().to_vec()))
}
