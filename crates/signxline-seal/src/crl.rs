//! An authority's revocation list (RFC 5280 section 5).

use der::Encode;
use der::asn1::{BitString, Uint};
use p256::ecdsa::DerSignature;
use p256::ecdsa::signature::Signer;
use signxline_store::{RevokedCertificate, SealCrl};
use spki::AlgorithmIdentifierOwned;
use time::{Duration, OffsetDateTime};
use x509_cert::Version;
use x509_cert::crl::{CertificateList, RevokedCert, TbsCertList};
use x509_cert::ext::pkix::CrlNumber;
use x509_cert::serial_number::SerialNumber;

use crate::authority::{Issuer, MakeError, extension, x509_time};

/// How long a list is valid. It is renewed long before.
const LIST_VALIDITY: Duration = Duration::days(30);

/// Signs the list with `number` of the certificates in `revoked`.
pub(crate) fn new_list(
    issuer: &Issuer,
    number: u64,
    this_update: OffsetDateTime,
    revoked: &[RevokedCertificate],
) -> Result<SealCrl, MakeError> {
    let next_update = this_update + LIST_VALIDITY;
    let signature = AlgorithmIdentifierOwned {
        oid: const_oid::db::rfc5912::ECDSA_WITH_SHA_256,
        parameters: None,
    };
    let entries: Result<Vec<RevokedCert>, MakeError> = revoked
        .iter()
        .map(|r| {
            Ok(RevokedCert {
                serial_number: SerialNumber::new(&r.serial)?,
                revocation_date: x509_time(r.revoked_at)?,
                crl_entry_extensions: None,
            })
        })
        .collect();
    let list = TbsCertList {
        version: Version::V2,
        signature: signature.clone(),
        issuer: issuer.certificate.tbs_certificate().subject().clone(),
        this_update: x509_time(this_update)?,
        next_update: Some(x509_time(next_update)?),
        // An empty list must be left out.
        revoked_certificates: Some(entries?).filter(|entries| !entries.is_empty()),
        crl_extensions: Some(vec![
            issuer.key_identifier()?,
            extension(false, &CrlNumber(Uint::new(&number.to_be_bytes())?))?,
        ]),
    };
    let signed: DerSignature = issuer.key.try_sign(&list.to_der()?)?;
    let list = CertificateList {
        tbs_cert_list: list,
        signature_algorithm: signature,
        signature: BitString::from_bytes(signed.as_bytes())?,
    };
    Ok(SealCrl {
        der: list.to_der()?,
        this_update,
        next_update,
    })
}
