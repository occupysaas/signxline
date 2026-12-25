//! The `log` driver: each mail becomes an `.eml` file and is sent to nobody.
//! For development and tests.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use lettre::message::Mailbox;
use uuid::Uuid;

use crate::message::message_id;
use crate::{EmailConfig, MailError, Mailer, Message};

/// In place of a panic's own text.
const PANICKED: &str = "the writing task panicked";

/// The files hold working links, so only their owner may read them: the folder
/// is made with mode 0700 and each file with 0600. A folder that is there
/// already and that others can open is refused, not changed: it may be in use
/// for something else.
pub struct LogMailer {
    dir: PathBuf,
    from: Mailbox,
}

impl LogMailer {
    /// Makes `email.dir`, so that a wrong one is found at the start.
    pub fn new(config: &EmailConfig) -> Result<LogMailer, MailError> {
        let from = config.sender()?;
        let dir = config.dir.clone();
        prepare(&dir).map_err(|e| MailError::Permanent(e.to_string()))?;
        Ok(LogMailer { dir, from })
    }
}

#[async_trait]
impl Mailer for LogMailer {
    fn message_id(&self, mail: Uuid) -> String {
        message_id(&self.from, mail)
    }

    async fn send(&self, message: &Message) -> Result<(), MailError> {
        let mail = message.to_email(&self.from)?.formatted();
        let dir = self.dir.clone();
        run(move || write(&dir, &mail)).await
    }
}

/// Runs `write` where it may block.
async fn run(write: impl FnOnce() -> io::Result<()> + Send + 'static) -> Result<(), MailError> {
    tokio::task::spawn_blocking(write)
        .await
        .unwrap_or_else(|_| Err(io::Error::other(PANICKED)))
        .map_err(|e| MailError::Retry(format!("can't write the mail to email.dir: {e}")))
}

/// Makes the folder if it isn't there, and refuses one that others can open.
fn prepare(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(dir)?.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::other(
                "email.dir can be opened by others, and mails hold working links; \
                 give it mode 0700 or name another folder",
            ));
        }
    }
    Ok(())
}

/// The name is the time, for the order, and a random ID.
fn write(dir: &Path, mail: &[u8]) -> io::Result<()> {
    prepare(dir)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let millis = now.unwrap_or_default().as_millis();
    write_as(dir, &format!("{millis:013}-{}", Uuid::new_v4()), mail)
}

/// The file gets its name once it is complete. If that fails, nothing is left.
fn write_as(dir: &Path, name: &str, mail: &[u8]) -> io::Result<()> {
    let part = dir.join(format!("{name}.part"));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&part)?;
    let written = file.write_all(mail);
    drop(file);
    let done = written.and_then(|()| fs::rename(&part, dir.join(format!("{name}.eml"))));
    if done.is_err() {
        // The first error is the one to report.
        let _ = fs::remove_file(&part);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text of a panic can quote the mail.
    #[tokio::test]
    async fn a_panic_is_not_quoted() {
        let link = "https://sign.example.com/s/Marigold".to_owned();
        let error = run(move || panic!("can't write {link}")).await.unwrap_err();
        assert!(matches!(error, MailError::Retry(_)));
        assert_eq!(
            error.to_string(),
            MailError::Retry(format!("can't write the mail to email.dir: {PANICKED}")).to_string()
        );
    }

    #[test]
    fn a_failed_write_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        // A folder has the name already, so the file can't get it.
        fs::create_dir(dir.path().join("a.eml")).unwrap();
        write_as(dir.path(), "a", b"mail").unwrap_err();
        assert!(!dir.path().join("a.part").exists());
        write_as(dir.path(), "b", b"mail").unwrap();
        assert_eq!(fs::read(dir.path().join("b.eml")).unwrap(), b"mail");
    }
}
