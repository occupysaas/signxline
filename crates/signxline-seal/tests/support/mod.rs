//! What the tests and `examples/validator_cases.rs` seal with: a PDF with a space for the
//! signature, authorities, and a timestamp authority that can be told to answer wrongly.
//! Certificates come from `rcgen` and tokens are put together here, so that the crate isn't
//! checked against itself. All keys are made at run time, and all dates are relative to now.

#![allow(dead_code)]

use axum::Router;
use axum::body::Bytes;
use axum::response::IntoResponse;
use axum::routing::post;
use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
use cms::content_info::{CmsVersion, ContentInfo};
use cms::signed_data::{
    CertificateSet, EncapsulatedContentInfo, SignedData, SignerIdentifier, SignerInfo, SignerInfos,
};
use const_oid::ObjectIdentifier;
use const_oid::db::{rfc5280, rfc5911, rfc5912};
use der::asn1::{Ia5String, Int, OctetString, SetOfVec};
use der::{Any, Decode, DecodePem, Encode, Sequence, Tag};
use p256::ecdsa::signature::Signer;
use p256::pkcs8::DecodePrivateKey;
use rcgen::{
    BasicConstraints, CertificateParams, CertificateRevocationListParams, CrlDistributionPoint,
    CustomExtension, DnType, IsCa, Issuer, KeyIdMethod, KeyPair, KeyUsagePurpose,
    PKCS_ECDSA_P256_SHA256, PKCS_ECDSA_P384_SHA384, RevocationReason, RevokedCertParams,
};
use sha2::{Digest, Sha256};
use signxline_seal::{PrivateKey, Space, Tsa};
use spki::AlgorithmIdentifierOwned;
use time::{Duration, OffsetDateTime};
use x509_cert::Certificate;
use x509_cert::attr::Attribute;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{AccessDescription, AuthorityInfoAccessSyntax};

const XMP: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/">
<pdfaid:part>2</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance>
</rdf:Description></rdf:RDF></x:xmpmeta>
<?xpacket end="w"?>"#;

/// The line in the page of [`pdf`]. It is never painted, so the page is blank.
pub const PAGE: &str = "0 0 m 100 100 l n";

/// A PDF of one page with an empty signature of `size` bytes, as spec §6.1 describes it, and
/// where that is. With `pdfa` it is PDF/A-2b, else its metadata is missing.
pub fn pdf(size: usize, pdfa: bool) -> (Vec<u8>, Space) {
    let metadata = if pdfa { " /Metadata 7 0 R" } else { "" };
    let date = now();
    let date = format!(
        "D:{:04}{:02}{:02}{:02}{:02}{:02}Z",
        date.year(),
        u8::from(date.month()),
        date.day(),
        date.hour(),
        date.minute(),
        date.second()
    );
    let (array, zeros) = (" ".repeat(40), "0".repeat(2 * size));
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /SigFlags 3 >>{metadata} >>"
        ),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R \
         /Annots [5 0 R] >>"
            .into(),
        format!("<< /Length {} >>\nstream\n{PAGE}\nendstream", PAGE.len()),
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Seal1) /V 6 0 R /Rect [0 0 0 0] /F 132 \
         /P 3 0 R >>"
            .into(),
        format!(
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /ETSI.CAdES.detached /M ({date}) \
             /ByteRange [{array}] /Contents <{zeros}> >>"
        ),
    ];
    if pdfa {
        objects.push(format!(
            "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{XMP}\nendstream",
            XMP.len()
        ));
    }
    // The comment of four high bytes marks the file as binary.
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        xref += &format!("{:010} 00000 n \n", out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let start = out.len();
    let id = "0123456789ABCDEF0123456789ABCDEF";
    out.extend(xref.bytes());
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /ID [<{id}> <{id}>] >>\nstartxref\n{start}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    let at = |what: &str| find(&out, what.as_bytes()).expect("the entry") + what.len();
    let (array_at, contents_at) = (at("/ByteRange "), at("/Contents <") - 1);
    let space = Space {
        contents: contents_at..contents_at + zeros.len() + 2,
        byte_range: array_at..array_at + array.len() + 2,
    };
    fill_byte_range(&mut out, &space);
    (out, space)
}

/// Writes the `/ByteRange` that covers all but the contents, padded with spaces.
pub fn fill_byte_range(pdf: &mut [u8], space: &Space) {
    let (start, end) = (space.contents.start, space.contents.end);
    let numbers = format!("0 {start} {end} {}", pdf.len() - end);
    let width = space.byte_range.len() - 2;
    pdf[space.byte_range.clone()].copy_from_slice(format!("[{numbers:<width$}]").as_bytes());
}

pub fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w == what)
}

/// The signature in a sealed file, without the zeros after it.
pub fn signature(pdf: &[u8], space: &Space) -> Vec<u8> {
    let hex = &pdf[space.contents.start + 1..space.contents.end - 1];
    let digit = |b: u8| char::from(b).to_digit(16).expect("a hex digit") as u8;
    let bytes: Vec<u8> = hex
        .chunks(2)
        .map(|d| digit(d[0]) << 4 | digit(d[1]))
        .collect();
    // `SEQUENCE` with a length of two bytes.
    assert_eq!(bytes[..2], [0x30, 0x82]);
    let length = 4 + usize::from(bytes[2]) * 256 + usize::from(bytes[3]);
    assert!(bytes[length..].iter().all(|b| *b == 0));
    bytes[..length].to_vec()
}

pub fn signed_data(cms: &[u8]) -> SignedData {
    let info = ContentInfo::from_der(cms).expect("ContentInfo");
    assert_eq!(info.content_type, rfc5911::ID_SIGNED_DATA);
    info.content.decode_as().expect("SignedData")
}

/// The one value of the attribute `oid`.
pub fn attribute(attributes: &SetOfVec<Attribute>, oid: ObjectIdentifier) -> Option<Any> {
    let found: Vec<_> = attributes.iter().filter(|a| a.oid == oid).collect();
    assert!(found.len() <= 1, "{oid} is there more than once");
    let attribute = found.first()?;
    assert_eq!(attribute.values.len(), 1);
    attribute.values.get(0).cloned()
}

/// The current time without its fraction, as certificates hold it.
pub fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .expect("zero is a valid nanosecond")
}

/// Certificates start an hour ago and lists five minutes ago, as those of the server do.
pub const CERTIFICATE_AGE: Duration = Duration::HOUR;
pub const LIST_AGE: Duration = Duration::minutes(5);

fn params(name: &str, age: Duration) -> CertificateParams {
    let mut p = CertificateParams::default();
    p.distinguished_name.push(DnType::CommonName, name);
    p.distinguished_name
        .push(DnType::OrganizationName, "signxline test");
    p.not_before = now() - age;
    p
}

/// `AuthorityInfoAccess` with the address of the authority's own certificate.
fn issuer_address() -> CustomExtension {
    let access = AuthorityInfoAccessSyntax(vec![AccessDescription {
        access_method: rfc5280::ID_AD_CA_ISSUERS,
        access_location: GeneralName::UniformResourceIdentifier(
            Ia5String::new("http://seal.example.test/seal/authority.cer").expect("address"),
        ),
    }]);
    CustomExtension::from_oid_content(
        &[1, 3, 6, 1, 5, 5, 7, 1, 1],
        access.to_der().expect("extension"),
    )
}

/// The extended key usage extension with `usages`.
fn extended_usage(usages: Vec<ObjectIdentifier>, critical: bool) -> CustomExtension {
    let usages = usages.to_der().expect("extended key usage");
    let mut extension = CustomExtension::from_oid_content(&[2, 5, 29, 37], usages);
    extension.set_criticality(critical);
    extension
}

/// A certificate, its key and its issuer's certificate.
#[derive(Clone)]
pub struct Issued {
    pub pkcs8: Vec<u8>,
    pub der: Vec<u8>,
    pub issuer: Vec<u8>,
}

impl Issued {
    pub fn key(&self) -> PrivateKey {
        PrivateKey::from_pkcs8_der(&self.pkcs8).expect("key")
    }

    pub fn chain(&self) -> Vec<Vec<u8>> {
        vec![self.der.clone(), self.issuer.clone()]
    }

    pub fn certificate(&self) -> Certificate {
        Certificate::from_der(&self.der).expect("certificate")
    }
}

pub struct Authority {
    pub pem: String,
    der: Vec<u8>,
    issuer: Issuer<'static, KeyPair>,
    age: Duration,
}

impl Authority {
    pub fn new(name: &str) -> Self {
        Self::with_age(name, CERTIFICATE_AGE)
    }

    /// An authority that started `age` ago, like all certificates it issues.
    pub fn with_age(name: &str, age: Duration) -> Self {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("key");
        let mut p = params(name, age);
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        p.not_after = p.not_before + Duration::days(20 * 365);
        let certificate = p.self_signed(&key).expect("certificate");
        Self {
            pem: certificate.pem(),
            der: certificate.der().to_vec(),
            issuer: Issuer::new(p, key),
            age,
        }
    }

    pub fn certificate(&self) -> Certificate {
        Certificate::from_pem(self.pem.as_bytes()).expect("certificate")
    }

    fn issue(
        &self,
        name: &str,
        key: KeyPair,
        usages: Vec<KeyUsagePurpose>,
        extensions: Vec<CustomExtension>,
    ) -> Issued {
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
        let certificate = p.signed_by(&key, &self.issuer).expect("certificate");
        Issued {
            pkcs8: key.serialize_der(),
            der: certificate.der().to_vec(),
            issuer: self.der.clone(),
        }
    }

    fn issue_seal_for(&self, name: &str, key: KeyPair) -> Issued {
        let usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::ContentCommitment,
        ];
        self.issue(name, key, usages, vec![])
    }

    pub fn issue_seal(&self, name: &str) -> Issued {
        self.issue_seal_for(
            name,
            KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("key"),
        )
    }

    pub fn issue_seal_p384(&self, name: &str) -> Issued {
        self.issue_seal_for(
            name,
            KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).expect("key"),
        )
    }

    /// The certificate of a timestamp authority. Its extended uses are normally
    /// `timeStamping` alone, and critical.
    pub fn issue_tsa(&self, usages: Vec<ObjectIdentifier>, critical: bool) -> Issued {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("key");
        self.issue(
            "signxline test timestamps",
            key,
            vec![KeyUsagePurpose::DigitalSignature],
            vec![extended_usage(usages, critical)],
        )
    }

    /// The authority's revocation list (DER), from `age` ago and valid for 30 days. The
    /// certificates in `revoked` are revoked now.
    pub fn crl(&self, revoked: &[&Issued], age: Duration) -> Vec<u8> {
        let this_update = now() - age;
        let revoked_certs = revoked
            .iter()
            .map(|issued| {
                let certificate = issued.certificate();
                let serial = certificate.tbs_certificate().serial_number();
                RevokedCertParams {
                    serial_number: serial.as_bytes().to_vec().into(),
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
        .expect("list")
        .der()
        .to_vec()
    }
}

/// `MessageImprint` (RFC 3161 section 2.4.1).
#[derive(Clone, Debug, PartialEq, Eq, Sequence)]
pub struct Imprint {
    pub hash_algorithm: AlgorithmIdentifierOwned,
    pub hashed_message: OctetString,
}

/// `TimeStampReq` (RFC 3161 section 2.4.1) as the crate should send it.
#[derive(Clone, Debug, Sequence)]
pub struct Request {
    pub version: u8,
    pub imprint: Imprint,
    pub nonce: Int,
    #[asn1(default = "Default::default")]
    pub cert_req: bool,
}

/// `TSTInfo` (RFC 3161 section 2.4.2).
#[derive(Clone, Debug, Sequence)]
pub struct Info {
    pub version: u8,
    pub policy: ObjectIdentifier,
    pub imprint: Imprint,
    pub serial_number: u64,
    pub time: Any,
    #[asn1(optional = "true")]
    pub nonce: Option<Int>,
}

/// `id-ct-TSTInfo` (RFC 3161 section 2.4.2).
pub const TST_INFO: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.1.4");
pub const SIGNING_CERTIFICATE_V2: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.2.47");
pub const TIME_STAMP_TOKEN: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.2.14");

/// A `GeneralizedTime` with a fraction, as many authorities send it.
pub fn generalized(time: OffsetDateTime) -> Any {
    let text = format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}.5Z",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second()
    );
    Any::new(Tag::GeneralizedTime, text.into_bytes()).expect("time")
}

pub fn sha256() -> AlgorithmIdentifierOwned {
    AlgorithmIdentifierOwned {
        oid: rfc5912::ID_SHA_256,
        parameters: None,
    }
}

/// `SigningCertificateV2` (RFC 5035 section 3) with the hash of one certificate, and nothing
/// that may be left out.
#[derive(Clone, Debug, Sequence)]
pub struct SigningCertificate {
    pub certs: Vec<CertId>,
}

#[derive(Clone, Debug, Sequence)]
pub struct CertId {
    pub hash: OctetString,
    #[asn1(optional = "true")]
    pub issuer_serial: Option<Any>,
}

/// A correct answer to `request` from the authority with the certificate `issued`.
pub fn info(request: &Request) -> Info {
    Info {
        version: 1,
        // Under the number for examples (RFC 5612).
        policy: ObjectIdentifier::new_unwrap("1.3.6.1.4.1.32473.1"),
        imprint: request.imprint.clone(),
        serial_number: 1,
        time: generalized(now()),
        nonce: Some(request.nonce.clone()),
    }
}

/// A token (DER) with `info`, signed by `issued`.
pub fn token(info: &Info, issued: &Issued) -> Vec<u8> {
    let content = info.to_der().expect("TSTInfo");
    let any = |value: &dyn Fn() -> der::Result<Any>| value().expect("a value");
    let attribute = |oid, value: Any| Attribute {
        oid,
        values: SetOfVec::try_from(vec![value]).expect("one value"),
    };
    let octets = |bytes: &[u8]| OctetString::new(bytes).expect("octets");
    let named = SigningCertificate {
        certs: vec![CertId {
            hash: octets(&Sha256::digest(&issued.der)),
            issuer_serial: None,
        }],
    };
    let attributes = SetOfVec::try_from(vec![
        attribute(
            rfc5911::ID_CONTENT_TYPE,
            any(&|| Any::encode_from(&TST_INFO)),
        ),
        attribute(
            rfc5911::ID_MESSAGE_DIGEST,
            any(&|| Any::encode_from(&octets(&Sha256::digest(&content)))),
        ),
        attribute(SIGNING_CERTIFICATE_V2, any(&|| Any::encode_from(&named))),
    ])
    .expect("attributes");
    let key = p256::ecdsa::SigningKey::from_pkcs8_der(&issued.pkcs8).expect("key");
    let signature: p256::ecdsa::DerSignature = key.sign(&attributes.to_der().expect("attributes"));
    let certificate = issued.certificate();
    let signer = SignerInfo {
        version: CmsVersion::V1,
        sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: certificate.tbs_certificate().issuer().clone(),
            serial_number: certificate.tbs_certificate().serial_number().clone(),
        }),
        digest_alg: sha256(),
        signed_attrs: Some(attributes),
        signature_algorithm: AlgorithmIdentifierOwned {
            oid: rfc5912::ECDSA_WITH_SHA_256,
            parameters: None,
        },
        signature: octets(signature.as_bytes()),
        unsigned_attrs: None,
    };
    let data = SignedData {
        version: CmsVersion::V3,
        digest_algorithms: SetOfVec::try_from(vec![sha256()]).expect("one algorithm"),
        encap_content_info: EncapsulatedContentInfo {
            econtent_type: TST_INFO,
            econtent: Some(any(&|| Any::encode_from(&octets(&content)))),
        },
        certificates: Some(
            CertificateSet::try_from(vec![CertificateChoices::Certificate(certificate)])
                .expect("one certificate"),
        ),
        crls: None,
        signer_infos: SignerInfos::try_from(vec![signer]).expect("one signer"),
    };
    ContentInfo {
        content_type: rfc5911::ID_SIGNED_DATA,
        content: any(&|| Any::encode_from(&data)),
    }
    .to_der()
    .expect("token")
}

/// `TimeStampResp` with a status and perhaps a token.
pub fn answer(status: u8, token: Option<&[u8]>) -> Vec<u8> {
    #[derive(Sequence)]
    struct Answer {
        status: Vec<u8>,
        #[asn1(optional = "true")]
        token: Option<Any>,
    }
    Answer {
        status: vec![status],
        token: token.map(|t| Any::from_der(t).expect("token")),
    }
    .to_der()
    .expect("answer")
}

/// Serves `answer` to every request on a port of its own and returns the address.
pub async fn serve<R, F>(answer: F) -> url::Url
where
    R: IntoResponse,
    F: Fn(Request) -> R + Clone + Send + Sync + 'static,
{
    let handler = move |body: Bytes| {
        let answer = answer.clone();
        async move { answer(Request::from_der(&body).expect("a request")) }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let address = listener.local_addr().expect("an address");
    let app = Router::new().route("/", post(handler));
    tokio::spawn(async move { axum::serve(listener, app).await });
    format!("http://{address}/").parse().expect("a URL")
}

/// A client of an authority that answers with what `answer` makes of a request, and trusts
/// `root`.
pub async fn tsa<F>(root: &Authority, answer: F) -> Tsa
where
    F: Fn(Request) -> Vec<u8> + Clone + Send + Sync + 'static,
{
    Tsa::new(serve(answer).await, vec![root.certificate()]).expect("a client")
}
