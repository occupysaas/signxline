//! The certificates that signxline makes itself (spec §6.2): authorities and the seal
//! certificates that they issue. All keys are ECDSA P-256.

use const_oid::AssociatedOid;
use const_oid::db::rfc5280::ID_AD_CA_ISSUERS;
use der::asn1::{GeneralizedTime, Ia5String, OctetString, UtcTime};
use der::{Decode, Encode};
use p256::ecdsa::{DerSignature, SigningKey};
use p256::elliptic_curve::Generate;
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey, SecretDocument};
use sha2::{Digest, Sha256};
use signxline_core::{AccountId, SealAuthorityId};
use spki::{SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef};
use time::{Duration, OffsetDateTime};
use x509_cert::builder::profile::BuilderProfile;
use x509_cert::builder::{Builder, CertificateBuilder};
use x509_cert::certificate::TbsCertificate;
use x509_cert::ext::Extension;
use x509_cert::ext::pkix::crl::dp::DistributionPoint;
use x509_cert::ext::pkix::name::{DistributionPointName, GeneralName};
use x509_cert::ext::pkix::{
    AccessDescription, AuthorityInfoAccessSyntax, AuthorityKeyIdentifier, BasicConstraints,
    CrlDistributionPoints, KeyUsage, KeyUsages, SubjectKeyIdentifier,
};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::time::{Time, Validity};
use x509_cert::{Certificate, builder};

/// Certificates start this long before now, so that a clock that is a little behind doesn't
/// take them for too new.
const CERTIFICATE_AGE: Duration = Duration::HOUR;

const AUTHORITY_YEARS: i32 = 20;
const SEAL_YEARS: i32 = 5;

pub(crate) const YEAR: Duration = Duration::days(365);

/// Why a certificate or list couldn't be made.
#[derive(thiserror::Error, Debug)]
#[error("a certificate or revocation list can't be made: {0}")]
pub struct MakeError(String);

macro_rules! make_error_from {
    ($($error:ty),*) => {
        $(impl From<$error> for MakeError {
            fn from(e: $error) -> MakeError {
                MakeError(e.to_string())
            }
        })*
    };
}
make_error_from!(
    der::Error,
    builder::Error,
    spki::Error,
    p256::pkcs8::Error,
    p256::ecdsa::Error
);

/// A new certificate and its key.
pub(crate) struct Made {
    pub certificate: Vec<u8>,
    /// PKCS#8, wiped when dropped.
    pub key: SecretDocument,
    pub serial: Vec<u8>,
    pub not_before: OffsetDateTime,
    pub not_after: OffsetDateTime,
}

/// An authority's certificate and key, ready to sign.
pub(crate) struct Issuer {
    pub certificate: Certificate,
    pub key: SigningKey,
    pub not_after: OffsetDateTime,
}

impl Issuer {
    pub fn new(certificate: &[u8], pkcs8: &[u8], not_after: OffsetDateTime) -> Option<Issuer> {
        let certificate = Certificate::from_der(certificate).ok()?;
        let key = SigningKey::from_pkcs8_der(pkcs8).ok()?;
        crate::PrivateKey::P256(key.clone())
            .matches(&certificate)
            .then_some(Issuer {
                certificate,
                key,
                not_after,
            })
    }

    /// `AuthorityKeyIdentifier` for what this authority signs.
    pub fn key_identifier(&self) -> Result<Extension, MakeError> {
        let own = self.certificate.tbs_certificate();
        let (_, id) = own
            .get_extension::<SubjectKeyIdentifier>()?
            .ok_or_else(|| MakeError("the authority has no key identifier".into()))?;
        extension(
            false,
            &AuthorityKeyIdentifier {
                key_identifier: Some(id.0),
                authority_cert_issuer: None,
                authority_cert_serial_number: None,
            },
        )
    }
}

/// Exactly the names and extensions it is given.
struct Profile {
    issuer: Name,
    subject: Name,
    extensions: Vec<Extension>,
}

impl BuilderProfile for Profile {
    fn get_issuer(&self, _subject: &Name) -> Name {
        self.issuer.clone()
    }

    fn get_subject(&self) -> Name {
        self.subject.clone()
    }

    fn build_extensions(
        &self,
        _spk: SubjectPublicKeyInfoRef<'_>,
        _issuer_spk: SubjectPublicKeyInfoRef<'_>,
        _tbs: &TbsCertificate,
    ) -> builder::Result<Vec<Extension>> {
        Ok(self.extensions.clone())
    }
}

pub(crate) fn extension<T: AssociatedOid + Encode>(
    critical: bool,
    value: &T,
) -> Result<Extension, MakeError> {
    Ok(Extension {
        extn_id: T::OID,
        critical,
        extn_value: OctetString::new(value.to_der()?)?,
    })
}

/// `time` as certificates and lists hold it: in two digits of the year up to 2049 (RFC 5280
/// section 4.1.2.5).
pub(crate) fn x509_time(time: OffsetDateTime) -> Result<Time, MakeError> {
    let seconds =
        u64::try_from(time.unix_timestamp()).map_err(|_| MakeError("a time before 1970".into()))?;
    let since = std::time::Duration::from_secs(seconds);
    Ok(if time.year() < 2050 {
        Time::UtcTime(UtcTime::from_unix_duration(since)?)
    } else {
        Time::GeneralTime(GeneralizedTime::from_unix_duration(since)?)
    })
}

/// 16 random bytes whose first two bits are 01, so that every number is positive and has the
/// same length.
fn new_serial() -> Result<[u8; 16], MakeError> {
    let mut serial = [0; 16];
    aws_lc_rs::rand::fill(&mut serial).map_err(|_| MakeError("no random numbers".into()))?;
    serial[0] = serial[0] & 0x3F | 0x40;
    Ok(serial)
}

/// A self-signed authority for 20 years.
pub(crate) fn new_authority(id: SealAuthorityId, now: OffsetDateTime) -> Result<Made, MakeError> {
    let key = SigningKey::generate();
    let name: Name = format!("CN=signxline seal authority {id}").parse()?;
    // RFC 7093 section 2, method 1.
    let public = SubjectPublicKeyInfoOwned::from_key(key.verifying_key())?;
    let hash = Sha256::digest(public.subject_public_key.raw_bytes());
    let extensions = vec![
        extension(
            true,
            &BasicConstraints {
                ca: true,
                path_len_constraint: Some(0),
            },
        )?,
        extension(true, &KeyUsage(KeyUsages::KeyCertSign | KeyUsages::CRLSign))?,
        extension(
            false,
            &SubjectKeyIdentifier(OctetString::new(hash[..20].to_vec())?),
        )?,
    ];
    let profile = Profile {
        issuer: name.clone(),
        subject: name,
        extensions,
    };
    let not_before = now - CERTIFICATE_AGE;
    make(
        profile,
        not_before,
        not_before + YEAR * AUTHORITY_YEARS,
        &key,
        &key,
    )
}

pub(crate) fn seal_subject(account: AccountId) -> Result<x509_cert::name::Name, MakeError> {
    Ok(format!("CN=signxline seal {account}").parse()?)
}

/// A seal certificate of `account` for 5 years, but no longer than its authority. `address`
/// is where the authority's files are served, without their extension.
pub(crate) fn new_seal(
    issuer: &Issuer,
    account: AccountId,
    address: Option<&str>,
    now: OffsetDateTime,
) -> Result<Made, MakeError> {
    let mut extensions = vec![
        extension(
            true,
            &BasicConstraints {
                ca: false,
                path_len_constraint: None,
            },
        )?,
        extension(
            true,
            &KeyUsage(KeyUsages::DigitalSignature | KeyUsages::NonRepudiation),
        )?,
        issuer.key_identifier()?,
    ];
    if let Some(address) = address {
        let uri = |extension: &str| {
            let address = Ia5String::new(&format!("{address}.{extension}"))?;
            der::Result::Ok(GeneralName::UniformResourceIdentifier(address))
        };
        let list = DistributionPoint {
            distribution_point: Some(DistributionPointName::FullName(vec![uri("crl")?])),
            reasons: None,
            crl_issuer: None,
        };
        extensions.push(extension(false, &CrlDistributionPoints(vec![list]))?);
        let certificate = AccessDescription {
            access_method: ID_AD_CA_ISSUERS,
            access_location: uri("cer")?,
        };
        extensions.push(extension(
            false,
            &AuthorityInfoAccessSyntax(vec![certificate]),
        )?);
    }
    let profile = Profile {
        issuer: issuer.certificate.tbs_certificate().subject().clone(),
        subject: seal_subject(account)?,
        extensions,
    };
    let not_before = now - CERTIFICATE_AGE;
    let not_after = (not_before + YEAR * SEAL_YEARS).min(issuer.not_after);
    make(
        profile,
        not_before,
        not_after,
        &SigningKey::generate(),
        &issuer.key,
    )
}

fn make(
    profile: Profile,
    not_before: OffsetDateTime,
    not_after: OffsetDateTime,
    key: &SigningKey,
    signer: &SigningKey,
) -> Result<Made, MakeError> {
    let serial = new_serial()?;
    let validity = Validity::new(x509_time(not_before)?, x509_time(not_after)?);
    let public = SubjectPublicKeyInfoOwned::from_key(key.verifying_key())?;
    let certificate =
        CertificateBuilder::new(profile, SerialNumber::new(&serial)?, validity, public)?
            .build::<_, DerSignature>(signer)?;
    Ok(Made {
        certificate: certificate.to_der()?,
        key: key.to_pkcs8_der()?,
        serial: serial.to_vec(),
        not_before,
        not_after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_never_outlives_its_authority() {
        let start = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let made = new_authority(SealAuthorityId::new(), start).unwrap();
        let issuer = Issuer::new(&made.certificate, made.key.as_bytes(), made.not_after).unwrap();
        for (years, seal_end) in [
            (1, start + YEAR * 6 - CERTIFICATE_AGE),
            (17, made.not_after),
        ] {
            let now = start + YEAR * years;
            let seal = new_seal(&issuer, AccountId::new(), None, now).unwrap();
            assert_eq!(seal.not_after, seal_end);
            let seal = Certificate::from_der(&seal.certificate).unwrap();
            let end = seal.tbs_certificate().validity().not_after;
            let end = i64::try_from(end.to_unix_duration().as_secs()).unwrap();
            assert_eq!(end, seal_end.unix_timestamp());
        }
    }

    /// Another authority's certificate doesn't go with the key.
    #[test]
    fn an_issuer_is_one_pair() {
        let start = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let [one, other] = [(); 2].map(|()| new_authority(SealAuthorityId::new(), start).unwrap());
        assert!(Issuer::new(&one.certificate, other.key.as_bytes(), one.not_after).is_none());
    }

    #[test]
    fn times_have_the_form_of_their_year() {
        let time = |s| OffsetDateTime::from_unix_timestamp(s).unwrap();
        // The first second of 2050 (RFC 5280 section 4.1.2.5).
        let limit = 2_524_608_000;
        assert!(matches!(x509_time(time(limit - 1)), Ok(Time::UtcTime(_))));
        assert!(matches!(x509_time(time(limit)), Ok(Time::GeneralTime(_))));
        assert!(x509_time(time(-1)).is_err());
    }
}
