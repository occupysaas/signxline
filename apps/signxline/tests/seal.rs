//! The seal's settings, routes, job and commands (Plan 1.6 spec §6.2).

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use assert_cmd::Command;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use rcgen::{CertificateParams, KeyPair, KeyUsagePurpose};
use signxline::seal::{SEAL_LISTS_KIND, SealListsHandler};
use signxline::worker::{JobHandler, handlers};
use signxline::{App, Boot, admin, bootstrap, seal};
use signxline_core::{AccountId, SealAuthorityId};
use signxline_store::{NewJob, SealCrl};
use time::{Duration, OffsetDateTime};

use tower::ServiceExt;
use x509_cert::Certificate;
use x509_cert::der::{Decode, DecodePem};
use x509_cert::ext::pkix::name::{DistributionPointName, GeneralName};
use x509_cert::ext::pkix::{AuthorityInfoAccessSyntax, CrlDistributionPoints};

type CertificateList = x509_cert::crl::CertificateList;

const URL: &str = "https://sign.example.test/base";
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

async fn app(dir: &Path) -> Arc<App> {
    let mut config = common::config(dir);
    config.seal.public_url = format!("{URL}/");
    Arc::new(bootstrap(config, Boot::Migrate).await.unwrap())
}

async fn get(app: &Arc<App>, path: &str) -> (StatusCode, String, Vec<u8>) {
    let request = Request::get(path).body(Body::empty()).unwrap();
    let router = signxline::server::router(app.clone(), &common::render_setup());
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    assert_eq!(
        response.headers().get(header::CACHE_CONTROL).unwrap(),
        if status.is_success() {
            "no-cache"
        } else {
            "no-store"
        }
    );
    let kind = response.headers().get(header::CONTENT_TYPE);
    let kind = kind.map_or("", |v| v.to_str().unwrap()).to_owned();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, kind, body.to_vec())
}

/// Both addresses in a certificate, with `URL` in front, lead to the files.
#[tokio::test]
async fn the_addresses_in_a_certificate_answer() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let account = admin::create_account(&app, "A", None).await.unwrap();
    let identity = app.seal().unwrap().keys.current(account).await.unwrap();
    app.seal().unwrap().sealer(&identity).unwrap();
    let leaf = Certificate::from_der(&identity.chain()[0]).unwrap();
    let leaf = leaf.tbs_certificate();
    let uri = |name: &GeneralName| match name {
        GeneralName::UniformResourceIdentifier(uri) => {
            uri.as_str().strip_prefix(URL).unwrap().to_owned()
        }
        other => panic!("{other:?}"),
    };
    let points = leaf.get_extension::<CrlDistributionPoints>().unwrap();
    let Some(DistributionPointName::FullName(names)) = &points.unwrap().1.0[0].distribution_point
    else {
        panic!("no address")
    };
    let list = uri(&names[0]);
    let access = leaf.get_extension::<AuthorityInfoAccessSyntax>().unwrap();
    let certificate = uri(&access.unwrap().1.0[0].access_location);

    let (status, kind, body) = get(&app, &certificate).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kind, "application/pkix-cert");
    assert_eq!(body, identity.chain()[1]);
    let (status, kind, body) = get(&app, &list).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kind, "application/pkix-crl");
    CertificateList::from_der(&body).unwrap();

    // The commands print the same.
    let printed = seal::export_ca(&app, None).await.unwrap();
    let printed = Certificate::from_pem(printed).unwrap();
    assert_eq!(
        printed,
        Certificate::from_der(&identity.chain()[1]).unwrap()
    );
    let printed = seal::export_crl(&app, None).await.unwrap();
    assert!(printed.starts_with("-----BEGIN X509 CRL-----\n"));
    let printed = CertificateList::from_pem(printed).unwrap();
    assert_eq!(printed, CertificateList::from_der(&body).unwrap());

    let id = list.strip_suffix(".crl").unwrap();
    let unknown = format!("/seal/{}", SealAuthorityId::new());
    for path in [
        format!("{unknown}.crl"),
        format!("{unknown}.cer"),
        format!("{id}.pem"),
        id.to_owned(),
        "/seal/x.crl".to_owned(),
    ] {
        assert_eq!(get(&app, &path).await.0, StatusCode::NOT_FOUND, "{path}");
    }

    // An authority without a list has no address for one.
    let authority = id.strip_prefix("/seal/").unwrap().parse().unwrap();
    let mut tx = app.store.begin().await.unwrap();
    tx.remove_seal_crl(authority).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(get(&app, &list).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, &certificate).await.0, StatusCode::OK);
    let error = seal::export_crl(&app, None).await.unwrap_err();
    assert!(error.to_string().contains("no revocation list"));
}

#[tokio::test]
async fn the_hourly_job_renews_the_lists() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let account = admin::create_account(&app, "A", None).await.unwrap();
    app.seal().unwrap().keys.current(account).await.unwrap();
    // A list that says it is 8 days old.
    let mut tx = app.store.begin().await.unwrap();
    let authority = tx.seal_authority_current().await.unwrap().unwrap();
    let list = SealCrl {
        this_update: OffsetDateTime::now_utc() - Duration::days(8),
        ..authority.crl.unwrap()
    };
    tx.put_seal_crl(authority.id, 5, &list).await.unwrap();
    let job = NewJob {
        kind: SEAL_LISTS_KIND.to_owned(),
        ..NewJob::default()
    };
    let job = tx.enqueue_job(job).await.unwrap();
    tx.commit().await.unwrap();

    let all = handlers(&app.config.api);
    assert!(all.contains_key(SEAL_LISTS_KIND));
    let job = app.store.get_job(job).await.unwrap().unwrap();
    SealListsHandler.run(&app, &job).await.unwrap();
    let mut tx = app.store.begin().await.unwrap();
    let authority = tx.seal_authority_current().await.unwrap().unwrap();
    assert_eq!(authority.crl_number, 6);
    assert!(authority.crl.unwrap().this_update > list.this_update + Duration::days(7));
}

// ------------------------------------------------------------------ settings

/// A certificate for itself, and its key, in `dir`.
fn own(
    dir: &Path,
    name: &str,
    key: &KeyPair,
    usage: KeyUsagePurpose,
    ends: Duration,
) -> (PathBuf, PathBuf) {
    let mut p = CertificateParams::default();
    p.key_usages = vec![usage];
    let now = OffsetDateTime::now_utc();
    (p.not_before, p.not_after) = (now - Duration::days(9), now + ends);
    let (certificate, pem) = (
        dir.join(format!("{name}.crt")),
        dir.join(format!("{name}.key")),
    );
    std::fs::write(&certificate, p.self_signed(key).unwrap().pem()).unwrap();
    std::fs::write(&pem, key.serialize_pem()).unwrap();
    (certificate, pem)
}

fn write_config(dir: &Path, seal: &str) -> PathBuf {
    let path = dir.join("config.yaml");
    let yaml = format!(
        "store:\n  url: sqlite://{0}/db.sqlite?mode=rwc\nblobs:\n  kind: disk\n  path: {0}/blobs\n\
         crypto:\n  master_key: {KEY}\nseal:\n{seal}",
        dir.display()
    );
    std::fs::write(&path, yaml).unwrap();
    path
}

fn signxline(config: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::cargo_bin("signxline")
        .unwrap()
        .arg("--config")
        .arg(config)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

/// Every role refuses settings that can't work, with the setting and the reason, and without
/// anything of a key or password.
#[test]
fn serve_refuses_a_seal_that_cannot_work() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let year = Duration::days(365);
    let ecdsa = || KeyPair::generate().unwrap();
    let signing = KeyUsagePurpose::DigitalSignature;
    let (good, good_key) = own(dir, "good", &ecdsa(), signing, year);
    let (_, other_key) = own(dir, "other", &ecdsa(), signing, year);
    let rsa = KeyPair::generate_for(&rcgen::PKCS_RSA_SHA256).unwrap();
    let (rsa, rsa_key) = own(dir, "rsa", &rsa, signing, year);
    let (old, old_key) = own(dir, "old", &ecdsa(), signing, -Duration::DAY);
    let (tls, tls_key) = own(dir, "tls", &ecdsa(), KeyUsagePurpose::KeyAgreement, year);
    let password = dir.join("password");
    std::fs::write(&password, "very-secret\n").unwrap();
    let pair = |c: &Path, k: &Path| {
        format!(
            "  certificate_file: {}\n  key_file: {}\n",
            c.display(),
            k.display()
        )
    };
    let (good_file, pass) = (good.display(), password.display());
    let cases = [
        (pair(&good, &other_key), "doesn't belong to the certificate"),
        (pair(&rsa, &rsa_key), "RSA"),
        (pair(&old, &old_key), "expired at"),
        (pair(&tls, &tls_key), "not for signing"),
        (pair(&good, &dir.join("none")), "seal.key_file: cannot read"),
        (
            format!("  certificate_file: {good_file}\n"),
            "set either seal.certificate_file and seal.key_file",
        ),
        (
            format!("  pkcs12_file: {good_file}\n  pkcs12_password_file: {pass}\n"),
            "seal.pkcs12_file",
        ),
        (
            format!("  pkcs12_password_file: {pass}\n"),
            "seal.pkcs12_file is not set",
        ),
        (
            "  public_url: sign.example.test\n".into(),
            "seal.public_url",
        ),
        (
            "  public_url: https://sign.example.test/?a=b\n".into(),
            "seal.public_url",
        ),
        (
            "  tsa_url: http://tsa.example.test\n".into(),
            "seal.tsa_ca_file is needed",
        ),
        (
            format!("  tsa_url: http://tsa.example.test\n  tsa_ca_file: {pass}\n"),
            "seal.tsa_ca_file",
        ),
        (
            format!("  tsa_url: http://tsa.example.test\n  tsa_ca_file: {good_file}\n"),
            "can't be used as a root",
        ),
        (
            format!("  tsa_ca_file: {good_file}\n"),
            "seal.tsa_url is not set",
        ),
    ];
    assert_eq!(
        signxline(&write_config(dir, " {}\n"), &["migrate"]).0,
        Some(0)
    );
    for (yaml, want) in cases {
        let config = write_config(dir, &yaml);
        for role in ["worker", "api", "all"] {
            let (code, _, err) = signxline(&config, &["serve", "--role", role]);
            assert_eq!(code, Some(2), "{yaml}{err}");
            assert!(err.contains(want), "{yaml}{err}");
            assert!(
                !err.contains("very-secret") && !err.contains("BEGIN"),
                "{err}"
            );
        }
    }
    // A good pair gets past the seal, to the hosts that this configuration lacks.
    let config = write_config(dir, &pair(&good, &good_key));
    let (_, _, err) = signxline(&config, &["serve"]);
    assert!(err.contains("hosts.oauth"), "{err}");
    // There is nothing to rotate then.
    let id = AccountId::new().to_string();
    let (code, _, err) = signxline(&config, &["keys", "rotate", "seal", "--account", &id]);
    assert_eq!(code, Some(1));
    assert!(err.contains("replace its files"), "{err}");
    let (_, _, err) = signxline(
        &config,
        &["keys", "rotate", "seal", "--account", &id, "--revoke"],
    );
    assert!(err.contains("operator"), "{err}");
}

// ------------------------------------------------------------------ commands

#[test]
fn the_commands_for_seal_keys() {
    let dir = tempfile::tempdir().unwrap();
    let config = write_config(dir.path(), "  public_url: ''\n");
    let run = |args: &[&str]| signxline(&config, args);
    let good = |args: &[&str]| {
        let (code, out, err) = run(args);
        assert_eq!(code, Some(0), "{args:?}: {err}");
        assert!(!format!("{out}{err}").contains("PRIVATE"));
        (out.trim().to_owned(), err)
    };
    good(&["migrate"]);
    for args in [["keys", "export-ca"], ["keys", "export-crl"]] {
        let (code, _, err) = run(&args);
        assert_eq!(code, Some(1));
        assert!(err.contains("no seal authority yet"), "{err}");
    }
    assert!(
        good(&["keys", "reset-crl"])
            .0
            .contains("no seal authority yet")
    );
    let account = good(&["account", "create", "--name", "A"]).0;
    let rotate = ["keys", "rotate", "seal", "--account", &account, "--revoke"];

    let (retired, err) = good(&rotate);
    assert!(err.contains("nothing was revoked"), "{err}");
    let (first, err) = good(&rotate[..5]);
    assert!(
        err.contains(&format!("replaced the key {retired}")),
        "{err}"
    );
    assert!(err.contains("--revoke --key"), "{err}");
    let list_keys = ["keys", "list", "seal", "--account", &account];
    let (out, _) = good(&list_keys);
    assert!(
        out.lines()
            .any(|line| line.starts_with(&retired) && line.contains("replaced ")),
        "{out}"
    );
    let (second, err) = good(&rotate);
    assert_ne!(first, second);
    let which = format!("revoked the key {first}");
    for part in [which.as_str(), "no longer pass", "timestamp"] {
        assert!(err.contains(part), "{err}");
    }
    let list = CertificateList::from_pem(good(&["keys", "export-crl"]).0).unwrap();
    let revoked = list.tbs_cert_list.revoked_certificates.unwrap();
    assert_eq!(revoked.len(), 1);
    let authority = Certificate::from_pem(good(&["keys", "export-ca"]).0).unwrap();
    assert_eq!(
        &list.tbs_cert_list.issuer,
        authority.tbs_certificate().subject()
    );

    let (out, _) = good(&["keys", "reset-crl"]);
    assert!(out.starts_with("this server's time: 2"), "{out}");
    let id = out.lines().nth(1).unwrap().split(':').next().unwrap();
    assert!(
        out.contains(&format!("{id}: new revocation list, number 5")),
        "{out}"
    );
    good(&["keys", "export-ca", "--authority", id]);
    let list = CertificateList::from_pem(good(&["keys", "export-crl", "--authority", id]).0);
    let kept = list.unwrap().tbs_cert_list.revoked_certificates.unwrap();
    assert_eq!(kept, revoked);
    let targeted = [
        "keys",
        "rotate",
        "seal",
        "--account",
        &account,
        "--revoke",
        "--key",
        &first,
    ];
    assert!(good(&targeted).1.contains("already revoked"));

    let older = [
        "keys",
        "rotate",
        "seal",
        "--account",
        &account,
        "--revoke",
        "--key",
        &retired,
    ];
    let (out, notes) = good(&older);
    assert!(out.is_empty() && notes.contains(&format!("revoked the key {retired}")));
    assert!(good(&older).1.contains("already revoked"));
    let list = CertificateList::from_pem(good(&["keys", "export-crl"]).0).unwrap();
    assert_eq!(list.tbs_cert_list.revoked_certificates.unwrap().len(), 2);

    let list = |account: &str| run(&["keys", "list", "seal", "--account", account]);
    let (code, out, err) = list(&account);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 4, "{out}");
    let states = [
        (&retired, "revoked 2"),
        (&first, "revoked 2"),
        (&second, "in use"),
    ];
    // Keys issued in the same second may appear in either order.
    let row = |id: &str| lines.iter().find(|line| line.starts_with(id)).unwrap();
    for (id, state) in states {
        assert!(row(id).contains(state), "{out}");
    }
    // The serial number is that of the revocation list, in hexadecimal digits.
    for entry in &revoked {
        let serial = entry.serial_number.as_bytes();
        let serial: String = serial.iter().map(|b| format!("{b:02x}")).collect();
        assert!(row(&first).contains(&serial), "{out}");
    }
    let (_, out, err) = list(&good(&["account", "create", "--name", "B"]).0);
    assert_eq!(out, "");
    assert!(err.contains("no seal key yet"), "{err}");

    let nobody = AccountId::new().to_string();
    let (code, _, err) = list(&nobody);
    assert_eq!(code, Some(1));
    assert!(err.contains("there is no account"), "{err}");
    let (code, _, err) = run(&["keys", "rotate", "seal", "--account", &nobody]);
    assert_eq!(code, Some(1));
    assert!(err.contains("there is no account"), "{err}");
}
