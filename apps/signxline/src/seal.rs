//! The seal of finished files (Plan 1.6 spec §6): its settings, the routes that serve each
//! authority's certificate and revocation list, the hourly renewal and the commands.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::{Deserialize, Serialize};
use signxline_core::{AccountId, SealAuthorityId, SealKeyId};
use signxline_oauth::SystemClock;
use signxline_seal::{
    Keys, KeysError, Reset, Rotation, SealError, SealIdentity, Sealer, Tsa, TsaError,
};
use signxline_store::{Job, SealAuthority};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use url::Url;
use x509_cert::Certificate;
use x509_cert::der::pem::{LineEnding, encode_string};
use zeroize::Zeroizing;

use crate::App;
use crate::config::ConfigError;
use crate::worker::{JobError, JobHandler};

/// The job kind that renews the revocation lists.
pub const SEAL_LISTS_KIND: &str = "seal.lists";

/// The `seal` section: how finished files are sealed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SealConfig {
    /// Where this server is reached from outside, as `https://sign.example.com`. New seal
    /// certificates name the revocation list and the authority's certificate below it, so it
    /// has to stay reachable for as long as files are checked. Empty: they name neither.
    pub public_url: String,
    /// The address of an RFC 3161 timestamp authority. Without one files are sealed at the
    /// lower level B-B.
    pub tsa_url: Option<String>,
    /// The certificates (PEM) to trust for the timestamps of `tsa_url`.
    pub tsa_ca_file: Option<PathBuf>,
    /// An own certificate for all accounts (PEM, with the authorities between it and its
    /// root), in place of those that signxline makes.
    pub certificate_file: Option<PathBuf>,
    /// The key of `certificate_file` (PEM without a password), ECDSA P-256 or P-384.
    pub key_file: Option<PathBuf>,
    /// Certificate and key in one PKCS#12 file instead.
    pub pkcs12_file: Option<PathBuf>,
    /// A file with the password of `pkcs12_file` in its first line.
    pub pkcs12_password_file: Option<PathBuf>,
}

/// What files are sealed with.
#[derive(Debug)]
pub struct Seal {
    pub keys: Keys,
    tsa: Option<Tsa>,
}

impl Seal {
    /// Seals with `identity`, and with a timestamp if `seal.tsa_url` is set.
    pub fn sealer(&self, identity: &SealIdentity) -> Result<Sealer, SealError> {
        identity.sealer(self.tsa.clone())
    }
}

fn invalid(setting: &str, why: impl std::fmt::Display) -> ConfigError {
    ConfigError::Invalid(format!("seal.{setting}: {why}"))
}

fn read(setting: &str, path: &Path) -> Result<Zeroizing<Vec<u8>>, ConfigError> {
    std::fs::read(path)
        .map(Zeroizing::new)
        .map_err(|e| invalid(setting, format!("cannot read {}: {e}", path.display())))
}

/// Reads an address. One with a password in it is refused, since addresses may be logged.
fn address(setting: &str, text: &str) -> Result<Url, ConfigError> {
    let url = Url::parse(text).map_err(|e| invalid(setting, e))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid(
            setting,
            "it needs to begin with http:// or https://",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid(setting, "it must not have a user name or password"));
    }
    Ok(url)
}

/// `seal.public_url` without its final `/`, or `None` if it is empty.
fn public_url(config: &SealConfig) -> Result<Option<String>, ConfigError> {
    if config.public_url.is_empty() {
        return Ok(None);
    }
    let url = address("public_url", &config.public_url)?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid(
            "public_url",
            "it must not have a query or fragment",
        ));
    }
    Ok(Some(url.as_str().trim_end_matches('/').to_owned()))
}

fn tsa(config: &SealConfig) -> Result<Option<Tsa>, ConfigError> {
    let (url, path) = match (&config.tsa_url, &config.tsa_ca_file) {
        (None, None) => return Ok(None),
        (Some(url), Some(path)) => (url, path),
        (Some(_), None) => {
            return Err(invalid(
                "tsa_url",
                "seal.tsa_ca_file is needed too, with the certificates to trust for it",
            ));
        }
        (None, Some(_)) => return Err(invalid("tsa_ca_file", "seal.tsa_url is not set")),
    };
    let url = address("tsa_url", url)?;
    let bad = |why: &str| invalid("tsa_ca_file", format!("{}: {why}", path.display()));
    let roots = Certificate::load_pem_chain(&read("tsa_ca_file", path)?)
        .map_err(|_| bad("it has a certificate that can't be read"))?;
    if roots.is_empty() {
        return Err(bad("it has no certificate"));
    }
    Tsa::new(url, roots).map(Some).map_err(|e| match e {
        TsaError::BadRoot(_) => bad(&e.to_string()),
        _ => invalid("tsa_url", e),
    })
}

/// The operator's own certificate, checked against `now`.
fn operator(config: &SealConfig, now: OffsetDateTime) -> Result<Option<SealIdentity>, ConfigError> {
    let (setting, path, identity) = match (
        &config.certificate_file,
        &config.key_file,
        &config.pkcs12_file,
    ) {
        (None, None, None) if config.pkcs12_password_file.is_some() => {
            return Err(invalid(
                "pkcs12_password_file",
                "seal.pkcs12_file is not set",
            ));
        }
        (None, None, None) => return Ok(None),
        (Some(certificate), Some(key), None) => {
            let certificates = read("certificate_file", certificate)?;
            let key = read("key_file", key)?;
            let identity = SealIdentity::from_pem(&certificates, &key);
            ("certificate_file", certificate, identity)
        }
        (None, None, Some(path)) => {
            let file = read("pkcs12_file", path)?;
            let password = match &config.pkcs12_password_file {
                Some(path) => read("pkcs12_password_file", path)?,
                None => Zeroizing::default(),
            };
            let password = std::str::from_utf8(&password)
                .map_err(|_| invalid("pkcs12_password_file", "it is not UTF-8"))?;
            let password = password.lines().next().unwrap_or_default();
            (
                "pkcs12_file",
                path,
                SealIdentity::from_pkcs12(&file, password),
            )
        }
        _ => {
            return Err(ConfigError::Invalid(
                "set either seal.certificate_file and seal.key_file, or seal.pkcs12_file".into(),
            ));
        }
    };
    let bad = |e| invalid(setting, format!("{}: {e}", path.display()));
    let identity = identity.map_err(bad)?;
    identity.check_validity(now).map_err(bad)?;
    Ok(Some(identity))
}

/// Reads the `seal` section and its files.
pub(crate) fn load(app: &App) -> Result<Seal, ConfigError> {
    let config = &app.config.seal;
    let operator = operator(config, OffsetDateTime::now_utc())?;
    Ok(Seal {
        keys: keys(app, operator)?,
        tsa: tsa(config)?,
    })
}

fn keys(app: &App, operator: Option<SealIdentity>) -> Result<Keys, ConfigError> {
    Ok(Keys::new(
        app.store.clone(),
        app.keys.clone(),
        Arc::new(SystemClock),
        public_url(&app.config.seal)?,
        operator,
    ))
}

// -------------------------------------------------------------------- routes

/// `/seal/<authority>.crl` and `/seal/<authority>.cer`, on every host and for everybody:
/// whoever checks a file asks for them.
pub fn router() -> Router<Arc<App>> {
    Router::new().route("/seal/{file}", get(authority_file))
}

async fn authority_file(state: State<Arc<App>>, file: UrlPath<String>) -> Response {
    let mut response = read_authority_file(state, file).await;
    let policy = if response.status().is_success() {
        "no-cache"
    } else {
        "no-store"
    };
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static(policy),
    );
    response
}

async fn read_authority_file(
    State(app): State<Arc<App>>,
    UrlPath(file): UrlPath<String>,
) -> Response {
    let Some((id, extension)) = file.rsplit_once('.') else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(id) = id.parse::<SealAuthorityId>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let authority = match find(&app, Some(id)).await {
        Ok(authority) => authority,
        Err(e) => {
            tracing::error!(error = %e, "a seal authority can't be read");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let found = authority.and_then(|authority| match extension {
        "crl" => Some(("application/pkix-crl", authority.crl?.der)),
        "cer" => Some(("application/pkix-cert", authority.certificate)),
        _ => None,
    });
    match found {
        Some((kind, der)) => ([(header::CONTENT_TYPE, kind)], der).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn find(app: &App, id: Option<SealAuthorityId>) -> anyhow::Result<Option<SealAuthority>> {
    Ok(keys(app, None)?.find_authority(id).await?)
}

// ----------------------------------------------------------------------- job

/// Renews the revocation lists that are due, and warns of what is wrong with the seal keys.
pub struct SealListsHandler;

#[async_trait]
impl JobHandler for SealListsHandler {
    async fn run(&self, app: &App, _job: &Job) -> Result<(), JobError> {
        // The lists come first: they don't depend on the operator's files.
        let keys = keys(app, None).map_err(|e| JobError::Permanent(e.to_string()))?;
        let renewed = keys.renew_lists().await;
        match app.seal() {
            Ok(seal) => seal.keys.warn_of_expiry(),
            Err(e) => tracing::warn!(error = %e, "no file can be sealed"),
        }
        // What is wrong with a list is logged and in the metric; the next run tries again.
        renewed
            .map(|_| ())
            .map_err(|e| JobError::Retry(e.to_string()))
    }
}

// ------------------------------------------------------------------ commands

const AFTER_REVOCATION: &str = "\
Files sealed with the revoked key no longer pass a check: nothing shows that they were sealed
before the revocation. Only a file with a timestamp (seal.tsa_url) from before it may still
pass, and not in every program. Sent envelopes don't change, and their files aren't sealed
again.";

/// What a command prints: the result on standard output, notes on standard error.
#[derive(Debug, Default)]
pub struct Output {
    pub result: String,
    pub notes: Vec<String>,
}

/// `keys rotate seal`.
pub async fn rotate(
    app: &App,
    account: AccountId,
    revoke: bool,
    target: Option<SealKeyId>,
) -> anyhow::Result<Output> {
    let config = &app.config.seal;
    let own = config.certificate_file.is_some() || config.pkcs12_file.is_some();
    if own && target.is_none() {
        anyhow::bail!(
            "all accounts use the operator certificate of the seal section; replace its files and \
             restart signxline instead. To revoke an internal key use --revoke --key <id>"
        );
    }
    let keys = keys(app, None)?;
    let done = match target {
        Some(id) => keys.revoke_key(account, id, !own).await?,
        None => keys.rotate(account, revoke).await?,
    };
    let mut out = outcome(account, revoke, done)?;
    if own {
        let note = "only the internal key is affected; the operator certificate remains active, \
                    and its issuer revokes it";
        out.notes.insert(0, note.into());
    }
    Ok(out)
}

/// What to say about `done`, which `keys rotate seal` did for `account`.
fn outcome(account: AccountId, revoke: bool, done: Rotation) -> anyhow::Result<Output> {
    let mut out = Output::default();
    match (&done.revoked, done.old) {
        (Some(serial), Some(old)) => out.notes.push(format!(
            "revoked the key {old}, whose certificate has the serial number {}\n{AFTER_REVOCATION}",
            hex(serial)
        )),
        (None, Some(old)) if revoke => out.notes.push(format!(
            "the key {old} was already revoked, so nothing changed"
        )),
        (_, None) if revoke => out
            .notes
            .push("the account has no seal key in use, so nothing was revoked".into()),
        (_, Some(old)) if done.new.is_ok() => out.notes.push(format!(
            "replaced the key {old}; the files sealed with it stay good. If it has leaked, run \
             \"signxline keys rotate seal --account {account} --revoke --key {old}\""
        )),
        _ => {}
    }
    if let Some(clock) = done.clock {
        out.notes.push(format!(
            "warning: the new revocation list has a time ahead of the clock, and some programs \
             refuse such a list: {clock}"
        ));
    }
    match done.new {
        Ok(Some(id)) => out.result = id.to_string(),
        Ok(None) => {}
        // The revocation, which is what matters, is done.
        Err(e @ KeysError::WrongClock(_)) if done.revoked.is_some() => {
            out.notes
                .push(format!("warning: there is no new key yet: {e}"));
        }
        Err(e) if done.revoked.is_some() => {
            anyhow::bail!("{}\nbut there is no new key: {e}", out.notes.join("\n"))
        }
        Err(e) => return Err(e.into()),
    }
    Ok(out)
}

fn hex(serial: &[u8]) -> String {
    serial.iter().map(|b| format!("{b:02x}")).collect()
}

/// `keys list seal`: one line for each key that signxline made for the account.
pub async fn list(app: &App, account: AccountId) -> anyhow::Result<Output> {
    let mut out = Output::default();
    let config = &app.config.seal;
    if config.certificate_file.is_some() || config.pkcs12_file.is_some() {
        let note = "all accounts use the operator certificate of the seal section; these are the \
                    keys that signxline made itself";
        out.notes.push(note.into());
    }
    let keys = keys(app, None)?.list(account).await?;
    if keys.is_empty() {
        out.notes.push("the account has no seal key yet".into());
        return Ok(out);
    }
    let mut lines = vec![format!(
        "{:36}  {:32}  {:20}  {:20}  STATE",
        "KEY", "CERTIFICATE SERIAL NUMBER", "VALID FROM", "VALID UNTIL"
    )];
    for key in keys {
        let state = match (key.revoked_at, key.replaced_at) {
            (Some(at), _) => format!("revoked {}", at.format(&Rfc3339)?),
            (None, Some(at)) => format!("replaced {}", at.format(&Rfc3339)?),
            (None, None) => "in use".to_owned(),
        };
        lines.push(format!(
            "{}  {:32}  {:20}  {:20}  {state}",
            key.id,
            hex(&key.serial),
            key.not_before.format(&Rfc3339)?,
            key.not_after.format(&Rfc3339)?,
        ));
    }
    out.result = lines.join("\n");
    Ok(out)
}

async fn authority(app: &App, id: Option<SealAuthorityId>) -> anyhow::Result<SealAuthority> {
    find(app, id).await?.ok_or_else(|| match id {
        Some(id) => anyhow::anyhow!("there is no seal authority {id}"),
        None => anyhow::anyhow!(
            "there is no seal authority yet: the first completed envelope makes it, or \
             \"signxline keys rotate seal --account <id>\""
        ),
    })
}

fn pem(label: &str, der: &[u8]) -> anyhow::Result<String> {
    encode_string(label, LineEnding::LF, der).map_err(|e| anyhow::anyhow!("PEM: {e}"))
}

/// `keys export-ca`: the authority's certificate as PEM.
pub async fn export_ca(app: &App, id: Option<SealAuthorityId>) -> anyhow::Result<String> {
    pem("CERTIFICATE", &authority(app, id).await?.certificate)
}

/// `keys export-crl`: the authority's revocation list as PEM.
pub async fn export_crl(app: &App, id: Option<SealAuthorityId>) -> anyhow::Result<String> {
    let authority = authority(app, id).await?;
    let list = authority.crl.ok_or_else(|| {
        anyhow::anyhow!("the seal authority {} has no revocation list", authority.id)
    })?;
    pem("X509 CRL", &list.der)
}

/// `keys reset-crl`.
pub async fn reset_crl(app: &App) -> anyhow::Result<String> {
    let (now, done) = keys(app, None)?.reset_lists().await?;
    let mut out = format!("this server's time: {}", now.format(&Rfc3339)?);
    if done.is_empty() {
        out.push_str("\nthere is no seal authority yet");
    }
    for (id, reset) in done {
        out.push_str(&match reset {
            Reset::List(number) => format!("\n{id}: new revocation list, number {number}"),
            Reset::NotStarted => format!(
                "\n{id}: starts in the future, so it is out of use and has no list until \
                 then; the next completion makes a new authority, which has to be trusted anew"
            ),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_rotation_says() {
        let account = AccountId::new();
        let (old, new) = (SealKeyId::new(), SealKeyId::new());
        let say = |revoke, old, revoked: Option<Vec<u8>>, new| {
            let done = Rotation {
                old,
                revoked,
                clock: None,
                new: Ok(new),
            };
            outcome(account, revoke, done).unwrap()
        };
        let first = say(false, None, None, Some(new));
        assert_eq!((first.result, first.notes.len()), (new.to_string(), 0));
        let replaced = say(false, Some(old), None, Some(new)).notes.join("\n");
        let command = format!("--account {account} --revoke --key {old}");
        assert!(replaced.contains(&command), "{replaced}");
        let revoked = say(true, Some(old), Some(vec![0x4f, 1]), Some(new));
        let revoked = revoked.notes.join("\n");
        assert!(revoked.contains(&format!("revoked the key {old}")) && revoked.contains("4f01"));
        // Another command was faster: there was a key.
        let late = say(true, Some(old), None, None).notes.join("\n");
        let already = format!("the key {old} was already revoked");
        assert!(
            late.contains(&already) && !late.contains("no seal key"),
            "{late}"
        );
        let none = say(true, None, None, Some(new)).notes.join("\n");
        assert!(none.contains("no seal key in use"), "{none}");
    }
}
