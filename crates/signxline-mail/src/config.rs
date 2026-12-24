//! The `email` configuration section (Plan 1.5 spec §7.4). As with `api`, the
//! app's `Config` holds it.

use std::net::IpAddr;
use std::path::PathBuf;

use lettre::message::Mailbox;
use serde::de::{Error as _, IgnoredAny};
use serde::{Deserialize, Deserializer, Serialize};
use signxline_core::Secret;
use uuid::Uuid;

use crate::MailError;

/// `email.from` of the `log` driver when it isn't set.
const LOG_FROM: &str = "signxline <signxline@localhost>";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Driver {
    Smtp,
    /// Writes each mail to a file in `email.dir` and sends nothing.
    Log,
}

/// How the connection to the SMTP server is encrypted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tls {
    /// Starts plain and must change to TLS before anything else is said.
    #[default]
    StartTls,
    /// TLS from the first byte.
    Implicit,
    /// Not encrypted: for a server on a loopback address only.
    None,
}

/// `email`: how mails are sent. `driver` has no default, so that a section
/// without it is refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmailConfig {
    pub driver: Driver,
    /// The sender of every mail, as `signxline <sign@example.com>` or the
    /// address alone. `smtp` needs it.
    #[serde(default)]
    pub from: Option<String>,
    /// The SMTP server's name or IP address. Its certificate must be for it.
    #[serde(default)]
    pub host: Option<String>,
    /// 587 with `starttls`, 465 with `implicit` and 25 with `none`, if not set.
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub tls: Tls,
    /// With `password`, or neither.
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default, deserialize_with = "password")]
    pub password: Option<Secret>,
    /// Where `log` writes. Only its owner may be able to open it.
    #[serde(default = "default_dir")]
    pub dir: PathBuf,
}

fn default_dir() -> PathBuf {
    PathBuf::from("./data/mail")
}

/// A password of digits alone is a number in YAML and in the environment. It
/// may have lost its leading zeros by now, and serde's own error would show it.
fn password<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Secret>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Text(Option<Secret>),
        Other(IgnoredAny),
    }
    match Given::deserialize(deserializer)? {
        Given::Text(password) => Ok(password),
        Given::Other(_) => Err(D::Error::custom(
            "the password is no text; put it in quotes",
        )),
    }
}

/// A setting of `email` that can't be used. It doesn't repeat the value.
#[derive(thiserror::Error, Clone, Copy, Debug, PartialEq, Eq)]
#[error("email.{key} {problem}")]
pub struct EmailConfigError {
    key: &'static str,
    problem: &'static str,
}

impl From<EmailConfigError> for MailError {
    fn from(e: EmailConfigError) -> MailError {
        MailError::Permanent(e.to_string())
    }
}

fn wrong<T>(key: &'static str, problem: &'static str) -> Result<T, EmailConfigError> {
    Err(EmailConfigError { key, problem })
}

impl EmailConfig {
    /// What dev mode uses without an `email` section: files in `./data/mail`.
    pub fn dev() -> EmailConfig {
        EmailConfig {
            driver: Driver::Log,
            from: None,
            host: None,
            port: None,
            tls: Tls::default(),
            user: None,
            password: None,
            dir: default_dir(),
        }
    }

    /// Whether the driver can work with these settings. It connects to nothing
    /// and makes no folder.
    pub fn check(&self) -> Result<(), EmailConfigError> {
        self.sender()?;
        if self.driver == Driver::Log {
            return Ok(());
        }
        let host = self.server()?;
        if self.port == Some(0) {
            return wrong("port", "is 0; it needs 1 to 65535");
        }
        // Not `localhost`: it is a name, and what it means is set elsewhere.
        let loopback = host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if self.tls == Tls::None && !loopback {
            return wrong(
                "tls",
                "is none, which needs a loopback address (127.0.0.1 or ::1) as email.host; \
                 use starttls or implicit",
            );
        }
        if self.user.is_some() != self.password.is_some() {
            return wrong(
                "user",
                "and email.password go together; set both or neither",
            );
        }
        Ok(())
    }

    /// The `Message-ID` of a mail, without angle brackets: the same at each
    /// attempt, so that a receiver can drop a mail that comes twice.
    pub fn message_id(&self, mail: Uuid) -> Result<String, EmailConfigError> {
        Ok(format!("{mail}@{}", self.sender()?.email.domain()))
    }

    /// `email.from`, read. Its address is ASCII, as every server takes it.
    pub(crate) fn sender(&self) -> Result<Mailbox, EmailConfigError> {
        let from = match (&self.from, self.driver) {
            (Some(from), _) => from.as_str(),
            (None, Driver::Log) => LOG_FROM,
            (None, Driver::Smtp) => return wrong("from", "is not set; the driver smtp needs it"),
        };
        match from.parse::<Mailbox>() {
            Ok(sender)
                if sender.email.to_string().is_ascii() && !from.contains(char::is_control) =>
            {
                Ok(sender)
            }
            _ => wrong(
                "from",
                "is no email address, as sign@example.com or signxline <sign@example.com>",
            ),
        }
    }

    /// `email.host`: a name, or an IP address without brackets.
    pub(crate) fn server(&self) -> Result<&str, EmailConfigError> {
        let Some(host) = &self.host else {
            return wrong("host", "is not set; the driver smtp needs it");
        };
        let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
        let host = bare.unwrap_or(host);
        let name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        if host.parse::<IpAddr>().is_ok() || !host.is_empty() && host.chars().all(name) {
            Ok(host)
        } else {
            wrong(
                "host",
                "is no host name or IP address; give it without scheme, port or path",
            )
        }
    }

    pub(crate) fn server_port(&self) -> u16 {
        self.port.unwrap_or(match self.tls {
            Tls::StartTls => 587,
            Tls::Implicit => 465,
            Tls::None => 25,
        })
    }
}
