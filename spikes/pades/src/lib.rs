//! Spike C (throwaway): a PAdES B-B seal built with RustCrypto crates.
//!
//! Built from ISO 32000-2 §12.8 (signature dictionary, `/ByteRange`,
//! `/Contents`), ETSI EN 319 142-1 §5 / §6.3 (PAdES baseline B-B:
//! `/SubFilter /ETSI.CAdES.detached`, `/M`, no CMS `signingTime`) and
//! RFC 5652 / RFC 5035 (detached SignedData, `contentType`, `messageDigest`,
//! `signingCertificateV2`).
//!
//! Steps:
//! 1. `incremental::append_incremental` adds a signature dictionary, a merged
//!    signature field / widget on page 1, and `/AcroForm` (`/SigFlags 3`).
//!    `/ByteRange` starts as sentinel numbers and `/Contents` as a hex string
//!    of `placeholder_bytes` zero bytes.
//! 2. The `/ByteRange` array is overwritten in place with a same-width,
//!    space-padded array, so no offset moves.
//! 3. SHA-256 over the two ranges, detached CMS SignedData (ECDSA P-256),
//!    hex-written into `/Contents` and zero-padded. A CMS blob larger than the
//!    placeholder is an error, never a truncated write.

use cms::builder::{SignedDataBuilder, SignerInfoBuilder};
use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
use cms::content_info::ContentInfo;
use cms::signed_data::{EncapsulatedContentInfo, SignedData, SignerIdentifier, SignerInfos};
use const_oid::ObjectIdentifier;
use der::asn1::{OctetString, SetOfVec};
use der::{Any, Decode, Encode, Sequence};
use lopdf::{Dictionary, Document, Object, StringFormat, dictionary};
use sha2::{Digest, Sha256};
use spki::AlgorithmIdentifierOwned;
use x509_cert::Certificate;
use x509_cert::attr::Attribute;
use x509_cert::ext::pkix::name::{GeneralName, GeneralNames};
use x509_cert::serial_number::SerialNumber;

pub mod authority;
pub mod cases;

pub struct SealKey {
    pub cert_der: Vec<u8>,
    pub chain_der: Vec<Vec<u8>>,
    pub key: p256::ecdsa::SigningKey,
}

#[derive(Debug)]
pub enum SealError {
    PlaceholderTooSmall { needed: usize, have: usize },
    Pdf(String),
    Cms(String),
}

impl std::fmt::Display for SealError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SealError::PlaceholderTooSmall { needed, have } => {
                write!(f, "signature /Contents placeholder too small: CMS needs {needed} bytes, placeholder has {have}")
            }
            SealError::Pdf(e) => write!(f, "PDF error: {e}"),
            SealError::Cms(e) => write!(f, "CMS error: {e}"),
        }
    }
}

impl std::error::Error for SealError {}

fn cms_err(e: impl std::fmt::Display) -> SealError {
    SealError::Cms(e.to_string())
}

// ---------------------------------------------------------------------------
// test CA

/// A self-signed P-256 CA (PEM) and a leaf seal key/certificate issued by it,
/// with `digitalSignature` and `nonRepudiation` key usage. Generated fresh on
/// every call; never persisted.
pub fn test_ca_and_seal_key() -> (Vec<u8>, SealKey) {
    let authority = authority::Authority::new("signxline spike test CA");
    (authority.cert_pem.clone().into_bytes(), authority.issue_seal("signxline spike seal"))
}

// ---------------------------------------------------------------------------
// RFC 5035 signingCertificateV2

/// `id-aa-signingCertificateV2` (RFC 5035 §3).
pub const ID_AA_SIGNING_CERTIFICATE_V2: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.2.47");

/// `id-aa-timeStampToken` (RFC 3161 appendix A).
pub const ID_AA_TIME_STAMP_TOKEN: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.2.14");

/// `IssuerSerial ::= SEQUENCE { issuer GeneralNames, serialNumber CertificateSerialNumber }`
#[derive(Clone, Debug, Sequence)]
struct IssuerSerial {
    issuer: GeneralNames,
    serial_number: SerialNumber,
}

/// `ESSCertIDv2 ::= SEQUENCE { hashAlgorithm DEFAULT id-sha256, certHash, issuerSerial OPTIONAL }`.
/// SHA-256 is the DEFAULT, so DER omits `hashAlgorithm`.
#[derive(Clone, Debug, Sequence)]
struct EssCertIdV2 {
    cert_hash: OctetString,
    issuer_serial: IssuerSerial,
}

/// `SigningCertificateV2 ::= SEQUENCE { certs SEQUENCE OF ESSCertIDv2, policies OPTIONAL }`
#[derive(Clone, Debug, Sequence)]
struct SigningCertificateV2 {
    certs: Vec<EssCertIdV2>,
}

fn signing_certificate_v2(cert: &Certificate, cert_der: &[u8]) -> Result<Attribute, SealError> {
    let v = SigningCertificateV2 {
        certs: vec![EssCertIdV2 {
            cert_hash: OctetString::new(Sha256::digest(cert_der).to_vec()).map_err(cms_err)?,
            issuer_serial: IssuerSerial {
                issuer: vec![GeneralName::DirectoryName(cert.tbs_certificate().issuer().clone())],
                serial_number: cert.tbs_certificate().serial_number().clone(),
            },
        }],
    };
    let any = Any::from_der(&v.to_der().map_err(cms_err)?).map_err(cms_err)?;
    let mut values = SetOfVec::new();
    values.insert(any).map_err(cms_err)?;
    Ok(Attribute { oid: ID_AA_SIGNING_CERTIFICATE_V2, values })
}

/// Gives the RFC 3161 token (DER) for a signature value.
pub type Timestamper<'a> = &'a dyn Fn(&[u8]) -> Vec<u8>;

/// Detached CMS SignedData (DER) over a precomputed SHA-256 digest. With a
/// timestamper, its token becomes the unsigned attribute `signature-time-stamp`
/// (RFC 3161 appendix A), which makes the seal B-T.
fn build_cms(digest: &[u8], key: &SealKey, timestamper: Option<Timestamper>) -> Result<Vec<u8>, SealError> {
    let eci = EncapsulatedContentInfo { econtent_type: const_oid::db::rfc5911::ID_DATA, econtent: None };
    let signed = sign_cms(&eci, Some(digest), key)?;
    let Some(timestamper) = timestamper else {
        return signed.to_der().map_err(cms_err);
    };
    let mut data: SignedData = signed.content.decode_as().map_err(cms_err)?;
    let mut signer = data.signer_infos.0.get(0).ok_or_else(|| cms_err("no signer"))?.clone();
    let token = Any::from_der(&timestamper(signer.signature.as_bytes())).map_err(cms_err)?;
    let stamp = Attribute { oid: ID_AA_TIME_STAMP_TOKEN, values: SetOfVec::try_from(vec![token]).map_err(cms_err)? };
    signer.unsigned_attrs = Some(vec![stamp].try_into().map_err(cms_err)?);
    data.signer_infos = SignerInfos(SetOfVec::try_from(vec![signer]).map_err(cms_err)?);
    ContentInfo { content_type: signed.content_type, content: Any::encode_from(&data).map_err(cms_err)? }.to_der().map_err(cms_err)
}

/// CMS SignedData with one ECDSA P-256 signer. `digest` is the SHA-256 of
/// detached content; without it, the content in `eci` is signed.
fn sign_cms(eci: &EncapsulatedContentInfo, digest: Option<&[u8]>, key: &SealKey) -> Result<ContentInfo, SealError> {
    let cert = Certificate::from_der(&key.cert_der).map_err(cms_err)?;
    let sha256 = AlgorithmIdentifierOwned { oid: const_oid::db::rfc5912::ID_SHA_256, parameters: None };
    let sid = SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
        issuer: cert.tbs_certificate().issuer().clone(),
        serial_number: cert.tbs_certificate().serial_number().clone(),
    });
    // contentType and messageDigest are added by the builder (cms 0.3 builder.rs
    // `finalize`); it adds no signingTime.
    let mut si = SignerInfoBuilder::new(sid, sha256.clone(), eci, digest).map_err(cms_err)?;
    si.add_signed_attribute(signing_certificate_v2(&cert, &key.cert_der)?).map_err(cms_err)?;

    let mut sd = SignedDataBuilder::new(eci);
    sd.add_digest_algorithm(sha256).map_err(cms_err)?;
    sd.add_certificate(CertificateChoices::Certificate(cert)).map_err(cms_err)?;
    for c in &key.chain_der {
        sd.add_certificate(CertificateChoices::Certificate(Certificate::from_der(c).map_err(cms_err)?))
            .map_err(cms_err)?;
    }
    sd.add_signer_info::<_, p256::ecdsa::DerSignature>(si, &key.key).map_err(cms_err)?;
    sd.build().map_err(cms_err)
}

// ---------------------------------------------------------------------------
// PDF

/// Sentinels written into `/ByteRange`, each 10 digits wide (enough for any
/// file under 10 GB), replaced in place after layout.
const BR_SENTINELS: [i64; 3] = [1_111_111_111, 2_222_222_222, 3_333_333_333];

/// `D:YYYYMMDDHHmmSSZ` for now (UTC), for `/M`.
fn pdf_date_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // civil-from-days (H. Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("D:{y:04}{m:02}{d:02}{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Add the signature dictionary, field/widget and AcroForm entries.
fn add_signature_objects(doc: &mut Document, placeholder_bytes: usize) -> Result<(), String> {
    let page = *doc.get_pages().get(&1).ok_or("document has no page 1")?;
    let sig = doc.add_object(dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "ETSI.CAdES.detached",
        "ByteRange" => vec![Object::Integer(0), BR_SENTINELS[0].into(), BR_SENTINELS[1].into(), BR_SENTINELS[2].into()],
        "Contents" => Object::String(vec![0u8; placeholder_bytes], StringFormat::Hexadecimal),
        "M" => Object::string_literal(pdf_date_now()),
    });
    // Merged field + widget, invisible (zero Rect), Print | Locked.
    let field = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Sig",
        "T" => Object::string_literal("Seal1"),
        "V" => sig,
        "Rect" => vec![0.into(), 0.into(), 0.into(), 0.into()],
        "F" => 132,
        "P" => page,
    });

    // page /Annots (direct array or indirect array object)
    let annots = doc.get_dictionary(page).map_err(|e| e.to_string())?.get(b"Annots").ok().cloned();
    match annots {
        Some(Object::Reference(r)) => doc.get_object_mut(r).and_then(Object::as_array_mut).map_err(|e| e.to_string())?.push(field.into()),
        Some(Object::Array(mut a)) => {
            a.push(field.into());
            doc.get_dictionary_mut(page).map_err(|e| e.to_string())?.set("Annots", a);
        }
        _ => doc.get_dictionary_mut(page).map_err(|e| e.to_string())?.set("Annots", vec![Object::from(field)]),
    }

    // catalog /AcroForm (direct or indirect), with /Fields and /SigFlags 3
    let af = doc.catalog().map_err(|e| e.to_string())?.get(b"AcroForm").ok().cloned();
    let edit = |d: &mut Dictionary| -> Result<Option<Object>, String> {
        let fields = d.get(b"Fields").ok().cloned();
        let mut ret = None;
        match fields {
            Some(Object::Array(mut a)) => {
                a.push(field.into());
                d.set("Fields", a);
            }
            Some(Object::Reference(r)) => ret = Some(Object::Reference(r)),
            _ => d.set("Fields", vec![Object::from(field)]),
        }
        d.set("SigFlags", 3);
        Ok(ret)
    };
    let indirect_fields = match af {
        Some(Object::Reference(r)) => edit(doc.get_dictionary_mut(r).map_err(|e| e.to_string())?)?,
        Some(Object::Dictionary(mut d)) => {
            let ret = edit(&mut d)?;
            doc.catalog_mut().map_err(|e| e.to_string())?.set("AcroForm", d);
            ret
        }
        _ => {
            let mut d = Dictionary::new();
            edit(&mut d)?;
            doc.catalog_mut().map_err(|e| e.to_string())?.set("AcroForm", d);
            None
        }
    };
    if let Some(Object::Reference(r)) = indirect_fields {
        doc.get_object_mut(r).and_then(Object::as_array_mut).map_err(|e| e.to_string())?.push(field.into());
    }
    Ok(())
}

fn find_after(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

/// Seal `pdf` with a PAdES B-B signature in an incremental update.
pub fn seal(pdf: &[u8], key: &SealKey, placeholder_bytes: usize) -> Result<Vec<u8>, SealError> {
    seal_with(pdf, key, placeholder_bytes, None)
}

/// Like [`seal`]; with a timestamper the seal is B-T.
pub fn seal_with(
    pdf: &[u8],
    key: &SealKey,
    placeholder_bytes: usize,
    timestamper: Option<Timestamper>,
) -> Result<Vec<u8>, SealError> {
    let mut err = None;
    let mut out = incremental::append_incremental(pdf, |doc| {
        if let Err(e) = add_signature_objects(doc, placeholder_bytes) {
            err = Some(e);
        }
    })
    .map_err(SealError::Pdf)?;
    if let Some(e) = err {
        return Err(SealError::Pdf(e));
    }

    // locate the placeholders, only in the appended update
    let mut hex_ph = vec![b'<'];
    hex_ph.extend(std::iter::repeat_n(b'0', 2 * placeholder_bytes));
    hex_ph.push(b'>');
    let start = find_after(&out, pdf.len(), &hex_ph).ok_or_else(|| SealError::Pdf("/Contents placeholder not found".into()))?;
    if find_after(&out, start + 1, &hex_ph).is_some() {
        return Err(SealError::Pdf("/Contents placeholder is not unique".into()));
    }
    let end = start + hex_ph.len(); // one past `>`
    let s0 = find_after(&out, pdf.len(), BR_SENTINELS[0].to_string().as_bytes())
        .ok_or_else(|| SealError::Pdf("/ByteRange placeholder not found".into()))?;
    let open = out[..s0].iter().rposition(|&b| b == b'[').ok_or_else(|| SealError::Pdf("/ByteRange [ not found".into()))?;
    let close = s0 + out[s0..].iter().position(|&b| b == b']').ok_or_else(|| SealError::Pdf("/ByteRange ] not found".into()))?;

    // ByteRange [0 start end len-end]; the gap is `<hex>` including delimiters
    let br = [0, start, end, out.len() - end];
    let width = close + 1 - open;
    let mut text = format!("[{} {} {} {}]", br[0], br[1], br[2], br[3]);
    if text.len() > width {
        return Err(SealError::Pdf("file too large for the /ByteRange placeholder".into()));
    }
    text.insert_str(text.len() - 1, &" ".repeat(width - text.len()));
    out[open..=close].copy_from_slice(text.as_bytes());

    let mut h = Sha256::new();
    h.update(&out[..start]);
    h.update(&out[end..]);
    let digest = h.finalize();

    let cms = build_cms(&digest, key, timestamper)?;
    if cms.len() > placeholder_bytes {
        return Err(SealError::PlaceholderTooSmall { needed: cms.len(), have: placeholder_bytes });
    }
    let hex: String = cms.iter().map(|b| format!("{b:02X}")).collect();
    out[start + 1..start + 1 + hex.len()].copy_from_slice(hex.as_bytes());
    Ok(out)
}
