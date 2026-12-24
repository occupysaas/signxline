//! Test authorities (Plan 1.6, task 1): a root that issues seal certificates or
//! timestamp certificates and signs its own revocation list, and an RFC 3161
//! timestamp authority. All keys are made at run time, and all dates are
//! relative to now.

use crate::{SealKey, sign_cms};
use cms::signed_data::EncapsulatedContentInfo;
use const_oid::ObjectIdentifier;
use der::asn1::{GeneralizedTime, Ia5String, OctetString};
use der::{Any, Decode, Encode, Sequence};
use p256::pkcs8::DecodePrivateKey;
use rcgen::{
    BasicConstraints, CertificateParams, CertificateRevocationListParams, CrlDistributionPoint,
    CustomExtension, DnType, IsCa, Issuer, KeyIdMethod, KeyPair, KeyUsagePurpose,
    PKCS_ECDSA_P256_SHA256, RevocationReason, RevokedCertParams,
};
use spki::AlgorithmIdentifierOwned;
use time::{Duration, OffsetDateTime};
use x509_cert::Certificate;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{AccessDescription, AuthorityInfoAccessSyntax};

/// The current time without its fraction, as certificates hold it.
fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .expect("zero is a valid nanosecond")
}

/// Certificates start an hour ago and lists five minutes ago, so that a
/// validator whose clock is a little behind doesn't refuse them as too new.
pub const CERTIFICATE_AGE: Duration = Duration::HOUR;
pub const LIST_AGE: Duration = Duration::minutes(5);

fn params(name: &str, age: Duration) -> CertificateParams {
    let mut p = CertificateParams::default();
    p.distinguished_name.push(DnType::CommonName, name);
    p.distinguished_name
        .push(DnType::OrganizationName, "signxline spike");
    p.not_before = now() - age;
    p
}

/// `AuthorityInfoAccess` (RFC 5280 section 4.2.2.1) with the address of the
/// authority's own certificate.
fn issuer_address() -> CustomExtension {
    let access = AuthorityInfoAccessSyntax(vec![AccessDescription {
        access_method: const_oid::db::rfc5280::ID_AD_CA_ISSUERS,
        access_location: GeneralName::UniformResourceIdentifier(
            Ia5String::new("http://seal.example.test/seal/authority.cer").expect("address"),
        ),
    }]);
    CustomExtension::from_oid_content(
        &[1, 3, 6, 1, 5, 5, 7, 1, 1],
        access.to_der().expect("extension"),
    )
}

pub struct Authority {
    pub cert_pem: String,
    cert_der: Vec<u8>,
    issuer: Issuer<'static, KeyPair>,
    age: Duration,
}

impl Authority {
    pub fn new(name: &str) -> Self {
        Self::with_age(name, CERTIFICATE_AGE)
    }

    /// An authority that started `age` ago, like all certificates it issues.
    pub fn with_age(name: &str, age: Duration) -> Self {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("CA key");
        let mut p = params(name, age);
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        p.not_after = p.not_before + Duration::days(20 * 365);
        let cert = p.self_signed(&key).expect("CA cert");
        Self {
            cert_pem: cert.pem(),
            cert_der: cert.der().to_vec(),
            issuer: Issuer::new(p, key),
            age,
        }
    }

    /// A certificate with a CRL distribution point, and its key.
    fn issue(
        &self,
        name: &str,
        usages: Vec<KeyUsagePurpose>,
        extensions: Vec<CustomExtension>,
    ) -> SealKey {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("key");
        let mut p = params(name, self.age);
        p.is_ca = IsCa::ExplicitNoCa;
        p.key_usages = usages;
        p.custom_extensions = extensions;
        p.custom_extensions.push(issuer_address());
        p.use_authority_key_identifier_extension = true;
        p.crl_distribution_points = vec![CrlDistributionPoint {
            uris: vec!["http://seal.example.test/seal/authority.crl".into()],
        }];
        p.not_after = p.not_before + Duration::days(5 * 365);
        let cert = p.signed_by(&key, &self.issuer).expect("cert");
        SealKey {
            cert_der: cert.der().to_vec(),
            chain_der: vec![self.cert_der.clone()],
            key: p256::ecdsa::SigningKey::from_pkcs8_der(&key.serialize_der())
                .expect("PKCS#8 -> p256"),
        }
    }

    pub fn issue_seal(&self, name: &str) -> SealKey {
        self.issue(
            name,
            vec![
                KeyUsagePurpose::DigitalSignature,
                KeyUsagePurpose::ContentCommitment,
            ],
            vec![],
        )
    }

    /// A timestamp authority. Its only extended key usage is `timeStamping`,
    /// marked critical (RFC 3161 section 2.3).
    pub fn issue_tsa(&self, name: &str) -> Tsa {
        let usage = vec![const_oid::db::rfc5280::ID_KP_TIME_STAMPING]
            .to_der()
            .expect("extended key usage");
        let mut extension = CustomExtension::from_oid_content(&[2, 5, 29, 37], usage);
        extension.set_criticality(true);
        Tsa(self.issue(
            name,
            vec![KeyUsagePurpose::DigitalSignature],
            vec![extension],
        ))
    }

    /// The authority's revocation list (DER), from `age` ago and valid for 30
    /// days. The certificates in `revoked` are revoked now.
    pub fn crl(&self, revoked: &[&SealKey], age: Duration) -> Vec<u8> {
        let this_update = now() - age;
        let revoked_certs = revoked
            .iter()
            .map(|key| {
                let cert = Certificate::from_der(&key.cert_der).expect("cert");
                RevokedCertParams {
                    serial_number: cert
                        .tbs_certificate()
                        .serial_number()
                        .as_bytes()
                        .to_vec()
                        .into(),
                    revocation_time: now(),
                    reason_code: Some(RevocationReason::KeyCompromise),
                    invalidity_date: None,
                }
            })
            .collect();
        CertificateRevocationListParams {
            this_update,
            next_update: this_update + Duration::days(30),
            crl_number: 1u64.into(),
            issuing_distribution_point: None,
            revoked_certs,
            key_identifier_method: KeyIdMethod::Sha256,
        }
        .signed_by(&self.issuer)
        .expect("CRL")
        .der()
        .to_vec()
    }
}

/// `id-ct-TSTInfo` (RFC 3161 section 2.4.2).
const ID_CT_TST_INFO: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.1.4");

/// `MessageImprint` (RFC 3161 section 2.4.1).
#[derive(Clone, Debug, Sequence)]
struct MessageImprint {
    hash_algorithm: AlgorithmIdentifierOwned,
    hashed_message: OctetString,
}

/// `TSTInfo` (RFC 3161 section 2.4.2) without its optional fields.
#[derive(Clone, Debug, Sequence)]
struct TstInfo {
    version: u8,
    policy: ObjectIdentifier,
    message_imprint: MessageImprint,
    serial_number: u64,
    gen_time: GeneralizedTime,
}

/// A timestamp authority.
pub struct Tsa(SealKey);

impl Tsa {
    /// A timestamp token (DER) for a SHA-256 hash.
    pub fn stamp(&self, sha256: &[u8]) -> Vec<u8> {
        let seconds = now()
            .unix_timestamp()
            .try_into()
            .expect("a time after 1970");
        let info = TstInfo {
            version: 1,
            // Under the number for examples (RFC 5612).
            policy: ObjectIdentifier::new_unwrap("1.3.6.1.4.1.32473.1"),
            message_imprint: MessageImprint {
                hash_algorithm: AlgorithmIdentifierOwned {
                    oid: const_oid::db::rfc5912::ID_SHA_256,
                    parameters: None,
                },
                hashed_message: OctetString::new(sha256).expect("hash"),
            },
            serial_number: 1,
            gen_time: GeneralizedTime::from_unix_duration(std::time::Duration::from_secs(seconds))
                .expect("time"),
        };
        let content = OctetString::new(info.to_der().expect("TSTInfo")).expect("TSTInfo");
        let eci = EncapsulatedContentInfo {
            econtent_type: ID_CT_TST_INFO,
            econtent: Some(Any::encode_from(&content).expect("TSTInfo")),
        };
        sign_cms(&eci, None, &self.0)
            .expect("token")
            .to_der()
            .expect("token")
    }
}
