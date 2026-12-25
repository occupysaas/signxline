//! Timestamps of an RFC 3161 authority.

use std::fmt;
use std::time::Duration;

use aws_lc_rs::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use cms::content_info::ContentInfo;
use cms::signed_data::{SignerIdentifier, SignerInfo};
use const_oid::ObjectIdentifier;
use const_oid::db::{rfc5280, rfc5911, rfc5912};
use der::asn1::{Int, OctetString, OctetStringRef, SetOfVec, Uint};
use der::{Any, Decode, Encode, Sequence, Tag, Tagged};
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use rustls_pki_types::{CertificateDer, SignatureVerificationAlgorithm, UnixTime};
use sha2::{Digest, Sha256, Sha384, Sha512};
use spki::AlgorithmIdentifierOwned;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};
use url::Url;
use webpki::{EndEntityCert, KeyUsage, anchor_from_trusted_cert, aws_lc_rs as algorithms};
use x509_cert::Certificate;
use x509_cert::attr::Attribute;
use x509_cert::ext::Extensions;
use x509_cert::ext::pkix::{ExtendedKeyUsage, SubjectKeyIdentifier};

use crate::cms::{IssuerSerial, SIGNING_CERTIFICATE, SIGNING_CERTIFICATE_V2};
use crate::cms::{SignedData, SigningCertificateV2};

/// How long a request may take, up to the last byte of its answer.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The largest answer that is read.
const MAX_ANSWER: usize = 64 << 10;

/// How far the authority's time may be from the server's.
const MAX_DIFFERENCE: time::Duration = time::Duration::minutes(5);

/// `id-ct-TSTInfo` (RFC 3161 section 2.4.2).
const TST_INFO: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.1.4");

/// The usage of [`rfc5280::ID_KP_TIME_STAMPING`], as `webpki` wants it.
const TIME_STAMPING: &[u8] = &[43, 6, 1, 5, 5, 7, 3, 8];

/// A timestamp authority. Its `Debug` output has only the host of `url`, which can hold a
/// password.
#[derive(Clone)]
pub struct Tsa {
    pub url: Url,
    /// The authorities whose timestamp certificates are trusted.
    pub roots: Vec<Certificate>,
    pub client: reqwest::Client,
}

impl fmt::Debug for Tsa {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tsa")
            .field("host", &self.url.host_str())
            .field("roots", &self.roots.len())
            .finish_non_exhaustive()
    }
}

/// Why there is no timestamp. None of these names the authority's address.
#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum TsaError {
    #[error("the timestamp authority can't be reached")]
    Unreachable,
    #[error("the timestamp authority took longer than 15 seconds")]
    TimedOut,
    #[error("the timestamp authority answered with HTTP status {0}")]
    Status(u16),
    #[error("the timestamp authority's answer is larger than 64 KB")]
    TooLarge,
    #[error("the timestamp authority refused the request (PKI status {0})")]
    NotGranted(u8),
    #[error("the timestamp authority's answer can't be read")]
    Malformed,
    #[error("the timestamp is for other data")]
    WrongImprint,
    #[error("the timestamp answers another request")]
    WrongNonce,
    #[error("the timestamp's signature is not valid")]
    BadSignature,
    #[error("the timestamp's certificate is not one that seal.tsa_ca_file vouches for")]
    Untrusted,
    #[error("the timestamp's certificate is not for timestamps alone, marked critical")]
    WrongUsage,
    #[error(
        "the timestamp says {theirs} and this server's clock {ours}, more than 5 minutes apart"
    )]
    WrongTime {
        theirs: OffsetDateTime,
        ours: OffsetDateTime,
    },
}

impl From<der::Error> for TsaError {
    fn from(_: der::Error) -> TsaError {
        TsaError::Malformed
    }
}

impl Tsa {
    /// An authority at `url`, with a client that follows no redirect.
    pub fn new(url: Url, roots: Vec<Certificate>) -> Result<Tsa, TsaError> {
        let mut client = reqwest::Client::builder()
            .user_agent(concat!("signxline-seal/", env!("CARGO_PKG_VERSION")))
            .redirect(Policy::none())
            .no_proxy();
        if url.scheme() == "http" {
            // Nothing to verify. By default the client can't be made on a system without
            // root certificates.
            client = client.tls_certs_only([]);
        }
        let client = client.build().map_err(|_| TsaError::Unreachable)?;
        Ok(Tsa { url, roots, client })
    }

    /// A timestamp token over the SHA-256 of `data`, checked.
    pub(crate) async fn stamp(&self, data: &[u8]) -> Result<Any, TsaError> {
        let hash = Sha256::digest(data);
        let mut nonce = [0; 8];
        aws_lc_rs::rand::fill(&mut nonce).map_err(|_| TsaError::Unreachable)?;
        let nonce = Uint::new(&nonce)?;
        let request = TimeStampReq {
            version: 1,
            message_imprint: MessageImprint {
                hash_algorithm: AlgorithmIdentifierOwned {
                    oid: rfc5912::ID_SHA_256,
                    parameters: None,
                },
                hashed_message: OctetString::new(hash.to_vec())?,
            },
            nonce: nonce.clone().into(),
            cert_req: true,
        };
        let request = request.to_der()?;
        let answer = tokio::time::timeout(TIMEOUT, self.send(request))
            .await
            .map_err(|_| TsaError::TimedOut)??;
        verify(
            &answer,
            &hash,
            &nonce.into(),
            &self.roots,
            OffsetDateTime::now_utc(),
        )
    }

    async fn send(&self, request: Vec<u8>) -> Result<Vec<u8>, TsaError> {
        let unreachable = |_| TsaError::Unreachable;
        let mut answer = self
            .client
            .post(self.url.clone())
            .header(CONTENT_TYPE, "application/timestamp-query")
            .body(request)
            .send()
            .await
            .map_err(unreachable)?;
        if answer.status().as_u16() != 200 {
            return Err(TsaError::Status(answer.status().as_u16()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(unreachable)? {
            if body.len() + chunk.len() > MAX_ANSWER {
                return Err(TsaError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

/// `MessageImprint` (RFC 3161 section 2.4.1).
#[derive(Clone, Debug, Sequence)]
struct MessageImprint {
    hash_algorithm: AlgorithmIdentifierOwned,
    hashed_message: OctetString,
}

/// `TimeStampReq` (RFC 3161 section 2.4.1), without a policy and extensions.
#[derive(Clone, Debug, Sequence)]
struct TimeStampReq {
    version: u8,
    message_imprint: MessageImprint,
    nonce: Int,
    cert_req: bool,
}

/// `PKIStatusInfo` (RFC 3161 section 2.4.2). Its texts are the authority's, so they are left
/// out of errors.
#[derive(Clone, Debug, Sequence)]
struct PkiStatusInfo {
    status: u8,
    #[asn1(optional = "true")]
    status_string: Option<Vec<Any>>,
    #[asn1(optional = "true")]
    fail_info: Option<der::asn1::BitString>,
}

/// `TimeStampResp` (RFC 3161 section 2.4.2).
#[derive(Clone, Debug, Sequence)]
struct TimeStampResp {
    status: PkiStatusInfo,
    #[asn1(optional = "true")]
    token: Option<ContentInfo>,
}

/// `Accuracy` (RFC 3161 section 2.4.2).
#[derive(Clone, Debug, Sequence)]
struct Accuracy {
    #[asn1(optional = "true")]
    seconds: Option<Int>,
    #[asn1(context_specific = "0", tag_mode = "IMPLICIT", optional = "true")]
    millis: Option<Int>,
    #[asn1(context_specific = "1", tag_mode = "IMPLICIT", optional = "true")]
    micros: Option<Int>,
}

/// `TSTInfo` (RFC 3161 section 2.4.2). `gen_time` is a `GeneralizedTime` that, unlike those
/// of the crate `der`, may have a fraction.
#[derive(Clone, Debug, Sequence)]
struct TstInfo {
    version: u8,
    policy: ObjectIdentifier,
    message_imprint: MessageImprint,
    serial_number: Int,
    gen_time: Any,
    #[asn1(optional = "true")]
    accuracy: Option<Accuracy>,
    #[asn1(default = "Default::default")]
    ordering: bool,
    #[asn1(optional = "true")]
    nonce: Option<Int>,
    #[asn1(context_specific = "0", tag_mode = "EXPLICIT", optional = "true")]
    tsa: Option<Any>,
    #[asn1(context_specific = "1", tag_mode = "IMPLICIT", optional = "true")]
    extensions: Option<Extensions>,
}

/// `ESSCertID` (RFC 2634 section 5.4.1), whose hash is a SHA-1.
#[derive(Clone, Debug, Sequence)]
struct EssCertId {
    cert_hash: OctetString,
    #[asn1(optional = "true")]
    issuer_serial: Option<IssuerSerial>,
}

/// `SigningCertificate` (RFC 2634 section 5.4).
#[derive(Clone, Debug, Sequence)]
struct SigningCertificate {
    certs: Vec<EssCertId>,
    #[asn1(optional = "true")]
    policies: Option<Vec<Any>>,
}

/// Checks an authority's `answer` to a request for `hash` with `nonce` (spec §6.3) and
/// returns the token in it.
fn verify(
    answer: &[u8],
    hash: &[u8],
    nonce: &Int,
    roots: &[Certificate],
    now: OffsetDateTime,
) -> Result<Any, TsaError> {
    let answer = TimeStampResp::from_der(answer)?;
    // 0 is granted, 1 granted with changes. What was granted is checked below.
    if answer.status.status > 1 {
        return Err(TsaError::NotGranted(answer.status.status));
    }
    let token = answer.token.ok_or(TsaError::Malformed)?;
    if token.content_type != rfc5911::ID_SIGNED_DATA {
        return Err(TsaError::Malformed);
    }
    let data: SignedData = token.content.decode_as()?;
    if data.encap_content_info.econtent_type != TST_INFO {
        return Err(TsaError::Malformed);
    }
    let content = data.encap_content_info.econtent.as_ref();
    let content: &OctetStringRef = content.ok_or(TsaError::Malformed)?.decode_as()?;

    let info = TstInfo::from_der(content.as_bytes())?;
    let critical = info.extensions.iter().flatten().any(|e| e.critical);
    if info.version != 1 || critical {
        return Err(TsaError::Malformed);
    }
    let imprint = &info.message_imprint;
    if imprint.hash_algorithm.oid != rfc5912::ID_SHA_256
        || imprint.hashed_message.as_bytes() != hash
    {
        return Err(TsaError::WrongImprint);
    }
    if info.nonce.as_ref() != Some(nonce) {
        return Err(TsaError::WrongNonce);
    }
    let theirs = gen_time(&info.gen_time).ok_or(TsaError::Malformed)?;
    if (theirs - now).abs() > MAX_DIFFERENCE {
        return Err(TsaError::WrongTime { theirs, ours: now });
    }

    let certificates = data.certificates.iter().flat_map(SetOfVec::iter);
    let certificates: Result<Vec<Vec<u8>>, _> = certificates.map(Encode::to_der).collect();
    let certificates = certificates?;
    let [signer] = data.signer_infos.as_slice() else {
        return Err(TsaError::Malformed);
    };
    let signed_by = certificates
        .iter()
        .find_map(|der| {
            let certificate = Certificate::from_der(der).ok()?;
            is_named(&certificate, &signer.sid).then_some((certificate, der))
        })
        .ok_or(TsaError::Untrusted)?;
    let (certificate, der) = signed_by;
    check_signature(signer, der, content.as_bytes())?;
    check_usage(&certificate)?;
    check_chain(der, &certificates, roots, theirs)?;
    Ok(Any::encode_from(&token)?)
}

/// The time of a `GeneralizedTime` in UTC, `YYYYMMDDhhmmss[.f…]Z`.
fn gen_time(value: &Any) -> Option<OffsetDateTime> {
    if value.tag() != Tag::GeneralizedTime {
        return None;
    }
    let text = std::str::from_utf8(value.value()).ok()?.strip_suffix('Z')?;
    let (whole, fraction) = text.split_once('.').unwrap_or((text, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if whole.len() != 14 || !digits(whole) || !digits(fraction) {
        return None;
    }
    let two = |at: usize| whole[at..at + 2].parse::<u8>().ok();
    let month = Month::try_from(two(4)?).ok()?;
    let date = Date::from_calendar_date(whole[..4].parse().ok()?, month, two(6)?).ok()?;
    let nanos: String = fraction
        .chars()
        .chain("000000000".chars())
        .take(9)
        .collect();
    let time = Time::from_hms_nano(two(8)?, two(10)?, two(12)?, nanos.parse().ok()?).ok()?;
    Some(PrimitiveDateTime::new(date, time).assume_utc())
}

/// Whether `sid` names `certificate`.
fn is_named(certificate: &Certificate, sid: &SignerIdentifier) -> bool {
    let certificate = certificate.tbs_certificate();
    match sid {
        SignerIdentifier::IssuerAndSerialNumber(id) => {
            id.issuer == *certificate.issuer() && id.serial_number == *certificate.serial_number()
        }
        SignerIdentifier::SubjectKeyIdentifier(id) => matches!(
            certificate.get_extension::<SubjectKeyIdentifier>(),
            Ok(Some((_, own))) if own == *id
        ),
    }
}

/// The one value of the one attribute `oid`.
fn value(attributes: &[Attribute], oid: ObjectIdentifier) -> Result<Option<&Any>, TsaError> {
    let mut found = attributes.iter().filter(|a| a.oid == oid);
    match (found.next(), found.next()) {
        (None, _) => Ok(None),
        (Some(attribute), None) if attribute.values.len() == 1 => Ok(attribute.values.get(0)),
        _ => Err(TsaError::Malformed),
    }
}

#[derive(Clone, Copy)]
enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    fn from_oid(oid: ObjectIdentifier) -> Option<Hash> {
        match oid {
            rfc5912::ID_SHA_256 => Some(Hash::Sha256),
            rfc5912::ID_SHA_384 => Some(Hash::Sha384),
            rfc5912::ID_SHA_512 => Some(Hash::Sha512),
            _ => None,
        }
    }

    fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha256 => Sha256::digest(data).to_vec(),
            Hash::Sha384 => Sha384::digest(data).to_vec(),
            Hash::Sha512 => Sha512::digest(data).to_vec(),
        }
    }
}

type Algorithm = &'static dyn SignatureVerificationAlgorithm;

/// The algorithms that a certificate or a token may be signed with: ECDSA, and RSA from 2048
/// bits, with SHA-2.
static ALGORITHMS: &[Algorithm] = &[
    algorithms::ECDSA_P256_SHA256,
    algorithms::ECDSA_P384_SHA256,
    algorithms::ECDSA_P521_SHA256,
    algorithms::ECDSA_P256_SHA384,
    algorithms::ECDSA_P384_SHA384,
    algorithms::ECDSA_P521_SHA384,
    algorithms::ECDSA_P256_SHA512,
    algorithms::ECDSA_P384_SHA512,
    algorithms::ECDSA_P521_SHA512,
    algorithms::RSA_PKCS1_2048_8192_SHA256,
    algorithms::RSA_PKCS1_2048_8192_SHA384,
    algorithms::RSA_PKCS1_2048_8192_SHA512,
];

/// Those of [`ALGORITHMS`] that a signer's identifier can stand for, one per kind of key. RSA
/// is often named alone there, with the hash of `digest_alg`.
fn algorithms_of(signer: &SignerInfo) -> Option<&'static [Algorithm]> {
    let rsa = |hash| match hash {
        Hash::Sha256 => &ALGORITHMS[9..10],
        Hash::Sha384 => &ALGORITHMS[10..11],
        Hash::Sha512 => &ALGORITHMS[11..12],
    };
    Some(match signer.signature_algorithm.oid {
        rfc5912::ECDSA_WITH_SHA_256 => &ALGORITHMS[0..3],
        rfc5912::ECDSA_WITH_SHA_384 => &ALGORITHMS[3..6],
        rfc5912::ECDSA_WITH_SHA_512 => &ALGORITHMS[6..9],
        rfc5912::SHA_256_WITH_RSA_ENCRYPTION => rsa(Hash::Sha256),
        rfc5912::SHA_384_WITH_RSA_ENCRYPTION => rsa(Hash::Sha384),
        rfc5912::SHA_512_WITH_RSA_ENCRYPTION => rsa(Hash::Sha512),
        rfc5912::RSA_ENCRYPTION => rsa(Hash::from_oid(signer.digest_alg.oid)?),
        _ => return None,
    })
}

/// Checks that `signer`, whose certificate is `der`, signed `content` as a timestamp.
fn check_signature(signer: &SignerInfo, der: &[u8], content: &[u8]) -> Result<(), TsaError> {
    let attributes = signer.signed_attrs.as_ref().ok_or(TsaError::Malformed)?;
    let get = |oid| value(attributes.as_slice(), oid);
    let content_type = get(rfc5911::ID_CONTENT_TYPE)?.ok_or(TsaError::Malformed)?;
    if content_type.decode_as::<ObjectIdentifier>()? != TST_INFO {
        return Err(TsaError::Malformed);
    }
    let hash = Hash::from_oid(signer.digest_alg.oid).ok_or(TsaError::BadSignature)?;
    let digest_of_content = get(rfc5911::ID_MESSAGE_DIGEST)?.ok_or(TsaError::Malformed)?;
    if digest_of_content.decode_as::<OctetString>()?.as_bytes() != hash.digest(content) {
        return Err(TsaError::BadSignature);
    }
    // The first certificate that the attribute names is the signer's.
    let named = if let Some(value) = get(SIGNING_CERTIFICATE_V2)? {
        let certs = value.decode_as::<SigningCertificateV2>()?.certs;
        let first = certs.first().ok_or(TsaError::Malformed)?;
        let hash = match &first.hash_algorithm {
            Some(algorithm) => Hash::from_oid(algorithm.oid).ok_or(TsaError::BadSignature)?,
            None => Hash::Sha256,
        };
        hash.digest(der) == first.cert_hash.as_bytes()
    } else {
        let value = get(SIGNING_CERTIFICATE)?.ok_or(TsaError::Malformed)?;
        let certs = value.decode_as::<SigningCertificate>()?.certs;
        let first = certs.first().ok_or(TsaError::Malformed)?;
        digest(&SHA1_FOR_LEGACY_USE_ONLY, der).as_ref() == first.cert_hash.as_bytes()
    };
    let signed = attributes.to_der()?;
    let certificate = CertificateDer::from(der);
    let certificate = EndEntityCert::try_from(&certificate).map_err(|_| TsaError::Untrusted)?;
    let algorithms = algorithms_of(signer).ok_or(TsaError::BadSignature)?;
    let signature = signer.signature.as_bytes();
    let valid = algorithms.iter().any(|algorithm| {
        certificate
            .verify_signature(*algorithm, &signed, signature)
            .is_ok()
    });
    if named && valid {
        Ok(())
    } else {
        Err(TsaError::BadSignature)
    }
}

/// Checks that timestamping is the only extended use of `certificate`, and marked critical
/// (RFC 3161 section 2.3).
fn check_usage(certificate: &Certificate) -> Result<(), TsaError> {
    match certificate
        .tbs_certificate()
        .get_extension::<ExtendedKeyUsage>()
    {
        Ok(Some((true, usage))) if usage.0 == [rfc5280::ID_KP_TIME_STAMPING] => Ok(()),
        _ => Err(TsaError::WrongUsage),
    }
}

/// Checks that the certificate `der` chains to one of `roots` at the time `at`.
fn check_chain(
    der: &[u8],
    certificates: &[Vec<u8>],
    roots: &[Certificate],
    at: OffsetDateTime,
) -> Result<(), TsaError> {
    let roots: Result<Vec<_>, _> = roots.iter().map(Encode::to_der).collect();
    let roots: Vec<_> = roots?.into_iter().map(CertificateDer::from).collect();
    let anchors: Vec<_> = roots
        .iter()
        .filter_map(|root| anchor_from_trusted_cert(root).ok())
        .collect();
    let others: Vec<_> = certificates
        .iter()
        .map(|c| CertificateDer::from(c.as_slice()))
        .collect();
    let at = u64::try_from(at.unix_timestamp()).map_err(|_| TsaError::Malformed)?;
    let at = UnixTime::since_unix_epoch(Duration::from_secs(at));
    let certificate = CertificateDer::from(der);
    EndEntityCert::try_from(&certificate)
        .and_then(|certificate| {
            // An authority above the signer may leave out the use.
            let usage = KeyUsage::required_if_present(TIME_STAMPING);
            certificate
                .verify_for_usage(ALGORITHMS, &anchors, &others, at, usage, None, None)
                .map(|_| ())
        })
        .map_err(|_| TsaError::Untrusted)
}

#[cfg(test)]
mod tests {
    use der::DecodePem;
    use time::macros::datetime;

    use super::*;

    const ROOT: &str = include_str!("../tests/fixtures/openssl-root.pem");
    const ANSWERS: [&[u8]; 2] = [
        include_bytes!("../tests/fixtures/openssl-sha1-id.tsr"),
        include_bytes!("../tests/fixtures/openssl-sha512.tsr"),
    ];
    const NONCE: [u8; 8] = [0xA0, 0xD4, 0xF1, 0x84, 0xC6, 0x26, 0x04, 0x8F];
    const NOW: OffsetDateTime = datetime!(2026-12-25 16:01 UTC);

    fn check(answer: &[u8], now: OffsetDateTime) -> Result<Any, TsaError> {
        let roots = [Certificate::from_pem(ROOT).unwrap()];
        let nonce = Uint::new(&NONCE).unwrap().into();
        verify(answer, &Sha256::digest("signxline"), &nonce, &roots, now)
    }

    #[test]
    fn answers_of_openssl() {
        for answer in ANSWERS {
            let token = check(answer, NOW).expect("a good answer").to_der().unwrap();
            // As it came, not encoded anew.
            assert!(answer.ends_with(&token));
            let late = check(answer, NOW + time::Duration::minutes(5));
            assert!(matches!(late, Err(TsaError::WrongTime { .. })));
        }
    }

    #[test]
    fn a_changed_answer_is_refused() {
        for answer in ANSWERS {
            // Every byte of the content, the signed attributes and the signature counts.
            // Not all others do: some bytes of the certificates and of the names of
            // algorithms say nothing that is checked.
            let end = answer.len();
            for at in (60..240).chain(end - 440..end - 280).chain(end - 256..end) {
                let mut changed = answer.to_vec();
                changed[at] ^= 1;
                assert!(check(&changed, NOW).is_err(), "byte {at}");
            }
        }
    }

    #[test]
    fn times() {
        let read = |text: &str| {
            gen_time(&Any::new(Tag::GeneralizedTime, text.as_bytes().to_vec()).unwrap())
        };
        let whole = datetime!(2026-12-25 16:00:07 UTC);
        assert_eq!(read("20261225160007Z"), Some(whole));
        let part = whole + time::Duration::milliseconds(70);
        assert_eq!(read("20261225160007.07Z"), Some(part));
        assert_eq!(read("20261225160007.0700000009Z"), Some(part));
        for bad in [
            "",
            "Z",
            "20261225160007",
            "202612251600Z",
            "20261225160007.Z",
            "20261225160007.-1Z",
            "20261325160007Z",
            "20261225250007Z",
            "+0261225160007Z",
            "20261225160007+0100",
            "2026122516000é",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }
}
