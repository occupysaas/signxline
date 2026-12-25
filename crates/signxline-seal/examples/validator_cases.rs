//! Writes the files of `tests/validators/run-table.sh`, sealed by this crate, each with the
//! authorities and revocation lists to judge it by: `<dir>/<case>/file.pdf`, `trust/` and
//! `crl/`.
//!
//! `cargo run -p signxline-seal --example validator_cases -- <dir>`

#[path = "../tests/support/mod.rs"]
mod support;

use std::path::Path;
use std::sync::Arc;

use const_oid::db::rfc5280;
use der::asn1::OctetString;
use signxline_core::{AccountId, KeyRing, MasterKey};
use signxline_oauth::FixedClock;
use signxline_seal::{Keys, Sealer, Tsa};
use signxline_store::{Account, store_from_url};
use support::{Authority, Issued, LIST_AGE, PAGE, answer, find, info, pdf, token, tsa};
use time::Duration;

const SIZE: usize = 16_384;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).expect("the folder to write to");
    let dir = Path::new(&dir);
    let authority = Authority::new("signxline test authority");
    let tsa_authority = Authority::new("signxline test timestamp root");
    let foreign = Authority::new("signxline test foreign authority");
    let key = authority.issue_seal("signxline test seal");

    // Every case trusts both authorities and has both lists. The foreign authority's list is
    // there too, so that only the missing trust is wrong.
    let write = |case: &str, pdf: &[u8], revoked: &[&Issued]| -> std::io::Result<()> {
        let dir = dir.join(case);
        std::fs::create_dir_all(dir.join("trust"))?;
        std::fs::create_dir_all(dir.join("crl"))?;
        std::fs::write(dir.join("file.pdf"), pdf)?;
        std::fs::write(dir.join("trust/seal.pem"), &authority.pem)?;
        std::fs::write(dir.join("trust/tsa.pem"), &tsa_authority.pem)?;
        std::fs::write(dir.join("crl/seal.crl"), authority.crl(revoked, LIST_AGE))?;
        std::fs::write(dir.join("crl/tsa.crl"), tsa_authority.crl(&[], LIST_AGE))?;
        std::fs::write(dir.join("crl/foreign.crl"), foreign.crl(&[], LIST_AGE))
    };

    let sealed = seal(&key, None, true).await;
    write("sealed", &sealed, &[])?;
    write("revoked", &sealed, &[&key])?;
    write("no-list", &sealed, &[])?;
    std::fs::remove_file(dir.join("no-list/crl/seal.crl"))?;
    let write_list = |case: &str, age: Duration| {
        write(case, &sealed, &[])?;
        std::fs::write(dir.join(case).join("crl/seal.crl"), authority.crl(&[], age))
    };
    write_list("old-list", Duration::hours(2))?;
    write_list("future-list", -Duration::HOUR)?;
    let p384 = authority.issue_seal_p384("signxline test P-384 seal");
    write("sealed-p384", &seal(&p384, None, true).await, &[])?;

    // The list ended ten days ago, long after the certificates started.
    let old = Authority::with_age("signxline test old authority", Duration::days(50));
    let sealed_by_old = seal(&old.issue_seal("signxline test old seal"), None, true).await;
    write("expired-list", &sealed_by_old, &[])?;
    let expired = dir.join("expired-list");
    std::fs::write(expired.join("trust/seal.pem"), &old.pem)?;
    std::fs::write(
        expired.join("crl/seal.crl"),
        old.crl(&[], Duration::days(40)),
    )?;
    let foreign_key = foreign.issue_seal("signxline test foreign seal");
    write("foreign", &seal(&foreign_key, None, true).await, &[])?;

    let issued = tsa_authority.issue_tsa(vec![rfc5280::ID_KP_TIME_STAMPING], true);
    let stamps = issued.clone();
    let good = tsa(&tsa_authority, move |request| {
        answer(0, Some(&token(&info(&request), &stamps)))
    });
    let stamped = seal(&key, Some(good.await), true).await;
    write("timestamped", &stamped, &[])?;
    write("wrong-timestamp", &wrong_timestamp(&stamped, &issued), &[])?;

    // Another digit in the page: the file still parses.
    let mut changed = sealed.clone();
    let at = find(&changed, PAGE.as_bytes()).expect("the page");
    changed[at] = b'1';
    write("changed", &changed, &[])?;

    write("not-pdfa", &seal(&key, None, false).await, &[])?;
    new_account(dir).await?;
    if std::env::args().nth(2).as_deref() == Some("--server") {
        let url =
            support::serve(move |request| answer(0, Some(&token(&info(&request), &issued)))).await;
        server_cases(&dir.canonicalize()?, url.as_str())?;
    }
    Ok(())
}

// The browser fixture owns the SQLite server. The other Tokio threads serve
// timestamp requests while the main thread waits for Playwright.
fn server_cases(dir: &Path, url: &str) -> std::io::Result<()> {
    let tsa = dir.join("timestamped");
    for level in ["B-B", "B-T"] {
        let output = dir.join(level);
        let mut test = std::process::Command::new("node_modules/.bin/playwright");
        test.current_dir("apps/signing-ui")
            .args([
                "test",
                "m1.spec.ts",
                "--project=chromium-1280",
                "--workers=1",
            ])
            .env("VALIDATOR_OUTPUT", &output)
            .env_remove("VALIDATOR_TSA")
            .env_remove("VALIDATOR_CA");
        if level == "B-T" {
            test.env("VALIDATOR_TSA", url)
                .env("VALIDATOR_CA", tsa.join("trust/tsa.pem"));
        }
        if !test.status()?.success() {
            return Err(std::io::Error::other(format!("M1 failed at {level}")));
        }
        if level == "B-T" {
            for case in std::fs::read_dir(output)? {
                let case = case?.path();
                for file in ["trust/tsa.pem", "crl/tsa.crl"] {
                    std::fs::copy(tsa.join(file), case.join(file))?;
                }
            }
        }
    }
    Ok(())
}

/// The first file of a new account, whose authority and revocation list are from the day
/// before, with the list that is served at that moment, and again once its key is revoked.
async fn new_account(dir: &Path) -> std::io::Result<()> {
    let store = store_from_url("sqlite::memory:").await.expect("a store");
    store.migrate().await.expect("the tables");
    let ring = KeyRing::new(MasterKey::generate());
    let accounts = [AccountId::new(), AccountId::new()];
    let mut tx = store.begin().await.expect("a transaction");
    for id in &accounts {
        let account = Account {
            id: *id,
            name: "test".into(),
            wrapped_key: ring.new_account_key().1,
            settings: serde_json::json!({}),
            created_at: support::now(),
        };
        tx.upsert_account(&account).await.expect("an account");
    }
    tx.commit().await.expect("the accounts");

    let clock = Arc::new(FixedClock::new(support::now() - Duration::DAY));
    let url = Some("http://seal.example.test".to_owned());
    let keys = Keys::new(store, ring, clock.clone(), url, None);
    keys.current(accounts[0]).await.expect("yesterday's key");
    clock.set(support::now());
    let identity = keys.current(accounts[1]).await.expect("a key");
    let sealer = identity.sealer(None).expect("a sealer");
    let (mut file, space) = pdf(SIZE, true);
    sealer.seal(&mut file, &space).await.expect("a seal");

    for case in ["new-account", "new-account-revoked"] {
        if case == "new-account-revoked" {
            let done = keys.rotate(accounts[1], true).await.expect("a revocation");
            assert!(done.revoked.is_some());
        }
        let authority = keys.find_authority(None).await.expect("the store");
        let authority = authority.expect("the authority");
        let dir = dir.join(case);
        std::fs::create_dir_all(dir.join("trust"))?;
        std::fs::create_dir_all(dir.join("crl"))?;
        std::fs::write(dir.join("file.pdf"), &file)?;
        std::fs::write(dir.join("trust/seal.cer"), &authority.certificate)?;
        let list = authority.crl.expect("its list").der;
        std::fs::write(dir.join("crl/seal.crl"), list)?;
    }
    Ok(())
}

async fn seal(key: &Issued, tsa: Option<Tsa>, pdfa: bool) -> Vec<u8> {
    let sealer = Sealer::new(key.key(), key.chain(), tsa).expect("a sealer");
    let (mut file, space) = pdf(SIZE, pdfa);
    sealer.seal(&mut file, &space).await.expect("a seal");
    file
}

/// `stamped` with a timestamp for another hash in place of its own. The crate doesn't take
/// such a token, so it is put in afterwards.
fn wrong_timestamp(stamped: &[u8], issued: &Issued) -> Vec<u8> {
    use cms::content_info::ContentInfo;
    use cms::signed_data::SignerInfos;
    use der::asn1::{Int, SetOfVec};
    use der::{Any, Decode, Encode};

    let start = find(stamped, b"/Contents <").expect("the signature") + 10;
    let length = 2 * SIZE + 2;
    let space = signxline_seal::Space {
        contents: start..start + length,
        byte_range: 0..0,
    };
    let mut info_of_seal =
        ContentInfo::from_der(&support::signature(stamped, &space)).expect("ContentInfo");
    let mut data = support::signed_data(&info_of_seal.to_der().expect("ContentInfo"));
    let request = support::Request {
        version: 1,
        imprint: support::Imprint {
            hash_algorithm: support::sha256(),
            hashed_message: OctetString::new([7; 32]).expect("a hash"),
        },
        nonce: Int::new(&[1]).expect("a number"),
        cert_req: true,
    };
    let token = Any::from_der(&token(&info(&request), issued)).expect("a token");
    let mut signer = data.signer_infos.0.get(0).expect("a signer").clone();
    let stamp = x509_cert::attr::Attribute {
        oid: support::TIME_STAMP_TOKEN,
        values: SetOfVec::try_from(vec![token]).expect("one token"),
    };
    signer.unsigned_attrs = Some(SetOfVec::try_from(vec![stamp]).expect("one attribute"));
    data.signer_infos = SignerInfos::try_from(vec![signer]).expect("one signer");
    info_of_seal.content = Any::encode_from(&data).expect("SignedData");
    let signature = info_of_seal.to_der().expect("ContentInfo");
    let hex: String = signature.iter().map(|b| format!("{b:02X}")).collect();
    let mut file = stamped.to_vec();
    let zeros = length - 2;
    file[start + 1..start + 1 + zeros].copy_from_slice(format!("{hex:0<zeros$}").as_bytes());
    file
}
