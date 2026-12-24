//! The `smtp` driver: one connection per mail, over `lettre`.
//!
//! It takes the steps itself instead of using lettre's transport. That has a
//! timeout for the TCP connection only, and doesn't say which step an error
//! comes from. lettre's errors also quote the server, which may repeat an
//! address or a line of the mail, so of a reply only the codes are kept.

use std::error::Error as _;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use lettre::message::Mailbox;
use lettre::transport::smtp::Error;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, Certificate, TlsParameters};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt};
use lettre::transport::smtp::extension::{ClientId, Extension, MailParameter};
use lettre::transport::smtp::response::{Response, Severity};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::message::message_id;
use crate::{EmailConfig, MailError, Mailer, Message, Tls};

/// How many connections may wait at once for the answer to `QUIT`.
const MAX_GOODBYES: usize = 8;

/// What isn't in the configuration.
#[derive(Clone, Debug)]
pub struct SmtpOptions {
    /// From looking up the name to the server's answer to `EHLO`; once more
    /// for the change to TLS.
    pub connect_timeout: Duration,
    /// Each command after that.
    pub command_timeout: Duration,
    /// Sending the content, until the server has taken it.
    pub content_timeout: Duration,
    /// A certificate (DER) to trust besides the system's, for tests.
    pub extra_root: Option<Vec<u8>>,
}

impl Default for SmtpOptions {
    fn default() -> SmtpOptions {
        SmtpOptions {
            connect_timeout: Duration::from_secs(30),
            command_timeout: Duration::from_secs(60),
            content_timeout: Duration::from_secs(300),
            extra_root: None,
        }
    }
}

/// Sends with `STARTTLS` or implicit TLS, or in plain text to a loopback
/// address. Without TLS where it is set, nothing about the mail is said.
pub struct SmtpMailer {
    from: Mailbox,
    host: String,
    port: u16,
    tls: Encryption,
    credentials: Option<Credentials>,
    /// The name given in `EHLO`: the domain of `email.from`.
    hello: ClientId,
    options: SmtpOptions,
    /// [`MAX_GOODBYES`].
    goodbyes: Arc<Semaphore>,
}

enum Encryption {
    StartTls(TlsParameters),
    Implicit(TlsParameters),
    /// [`EmailConfig::check`] has seen that the server is on loopback.
    None,
}

/// The steps of a delivery, as an error names them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Connect,
    StartTls,
    SignIn,
    Sender,
    Recipient,
    Data,
    Content,
}

impl Step {
    /// The error of a step that got no answer it can use. Without one to the
    /// content nobody knows whether the server has kept the mail.
    fn unanswered(self, text: String) -> MailError {
        match self {
            Step::Content => MailError::Unknown(text),
            _ => MailError::Retry(text),
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Step::Connect => "connecting to the mail server",
            Step::StartTls => "changing to TLS with the mail server",
            Step::SignIn => "signing in to the mail server",
            Step::Sender => "naming the sender to the mail server",
            Step::Recipient => "naming the recipient to the mail server",
            Step::Data | Step::Content => "handing the mail to the mail server",
        })
    }
}

impl SmtpMailer {
    pub fn new(config: &EmailConfig, options: SmtpOptions) -> Result<SmtpMailer, MailError> {
        config.check()?;
        let from = config.sender()?;
        let host = config.server()?.to_owned();
        let parameters = || {
            let mut builder = TlsParameters::builder(host.clone());
            if let Some(root) = &options.extra_root {
                builder = builder.add_root_certificate(Certificate::from_der(root.clone())?);
            }
            builder.build()
        };
        let failed = |e: Error| MailError::Permanent(format!("TLS for mails can't be set up: {e}"));
        let tls = match config.tls {
            Tls::StartTls => Encryption::StartTls(parameters().map_err(failed)?),
            Tls::Implicit => Encryption::Implicit(parameters().map_err(failed)?),
            Tls::None => Encryption::None,
        };
        let credentials = config.user.clone().zip(config.password.as_ref());
        Ok(SmtpMailer {
            hello: ClientId::Domain(from.email.domain().to_owned()),
            port: config.server_port(),
            credentials: credentials
                .map(|(user, password)| Credentials::new(user, password.expose().to_owned())),
            from,
            host,
            tls,
            options,
            goodbyes: Arc::new(Semaphore::new(MAX_GOODBYES)),
        })
    }

    /// Connected, encrypted as set, and signed in.
    async fn connect(&self) -> Result<AsyncSmtpConnection, MailError> {
        let limit = self.options.connect_timeout;
        let implicit = match &self.tls {
            Encryption::Implicit(parameters) => Some(parameters.clone()),
            _ => None,
        };
        // A name can have several addresses; a dead one leaves time for the next.
        let one_address = Some(limit / 2);
        let server = (self.host.as_str(), self.port);
        let connecting =
            AsyncSmtpConnection::connect_tokio1(server, one_address, &self.hello, implicit, None);
        let mut connection = step(Step::Connect, limit, connecting).await?;
        if let Encryption::StartTls(parameters) = &self.tls {
            if !connection.can_starttls() {
                return Err(MailError::Retry(
                    "the mail server doesn't offer STARTTLS".to_owned(),
                ));
            }
            let changing = connection.starttls(parameters.clone(), &self.hello);
            step(Step::StartTls, limit, changing).await?;
        }
        if let Some(credentials) = &self.credentials {
            let mechanisms = [Mechanism::Plain, Mechanism::Login];
            if connection
                .server_info()
                .get_auth_mechanism(&mechanisms)
                .is_none()
            {
                return Err(MailError::Retry(
                    "the mail server offers neither PLAIN nor LOGIN to sign in".to_owned(),
                ));
            }
            let signing_in = connection.auth(&mechanisms, credentials);
            step(Step::SignIn, self.options.command_timeout, signing_in).await?;
        }
        Ok(connection)
    }

    async fn deliver(
        &self,
        connection: &mut AsyncSmtpConnection,
        mail: &lettre::Message,
    ) -> Result<(), MailError> {
        use Severity::{PositiveCompletion, PositiveIntermediate};
        let envelope = mail.envelope();
        let mut parameters = Vec::new();
        // The texts are always encoded as ASCII; only an address can't be.
        if envelope.to().iter().any(|to| !to.to_string().is_ascii()) {
            if !connection
                .server_info()
                .supports_feature(Extension::SmtpUtfEight)
            {
                return Err(MailError::Permanent(
                    "the mail server takes no address with characters outside ASCII".to_owned(),
                ));
            }
            parameters.push(MailParameter::SmtpUtfEight);
        }

        let limit = self.options.command_timeout;
        let sender = Mail::new(envelope.from().cloned(), parameters);
        let reply = step(Step::Sender, limit, connection.command(sender)).await?;
        expect(Step::Sender, &reply, PositiveCompletion)?;
        for to in envelope.to() {
            let recipient = Rcpt::new(to.clone(), Vec::new());
            let reply = step(Step::Recipient, limit, connection.command(recipient)).await?;
            expect(Step::Recipient, &reply, PositiveCompletion)?;
        }
        let reply = step(Step::Data, limit, connection.command(Data)).await?;
        expect(Step::Data, &reply, PositiveIntermediate)?;
        let content = mail.formatted();
        let limit = self.options.content_timeout;
        let reply = step(Step::Content, limit, connection.message(&content)).await?;
        expect(Step::Content, &reply, PositiveCompletion)
    }
}

#[async_trait]
impl Mailer for SmtpMailer {
    fn message_id(&self, mail: Uuid) -> String {
        message_id(&self.from, mail)
    }

    async fn send(&self, message: &Message) -> Result<(), MailError> {
        let mail = message.to_email(&self.from)?;
        let mut connection = self.connect().await?;
        self.deliver(&mut connection, &mail).await?;
        // The server has the mail, so nothing that happens now is an error. Nor
        // may it keep the caller from recording that. Where too many wait already,
        // the connection is closed without a goodbye.
        if let Ok(permit) = self.goodbyes.clone().try_acquire_owned() {
            tokio::spawn(async move {
                let goodbye = connection.quit();
                let _ = tokio::time::timeout(Duration::from_secs(5), goodbye).await;
                drop(permit);
            });
        }
        Ok(())
    }
}

async fn step<T>(
    step: Step,
    limit: Duration,
    work: impl Future<Output = Result<T, Error>>,
) -> Result<T, MailError> {
    match tokio::time::timeout(limit, work).await {
        Ok(done) => done.map_err(|e| failure(step, &e)),
        Err(_) => Err(step.unanswered(format!("{step}: no answer in time"))),
    }
}

/// A refusal is final only when it is about this mail: its recipient or its
/// content. Before those steps, `5xx` is about the server or the settings (a
/// wrong password, a sender it doesn't know), which someone can put right.
///
/// It can be about the settings at those steps too, since many servers hold
/// such a refusal back until then. `530`, `535` and the enhanced codes `5.7.x`
/// (RFC 3463: security or policy) say so. Some of them do mean the mail, and
/// then the job's limit of attempts ends it.
fn failure(step: Step, error: &Error) -> MailError {
    if let Some(code) = error.status() {
        let code = code.to_string();
        let enhanced = enhanced_code(error);
        let settings =
            matches!(code.as_str(), "530" | "535") || matches!(enhanced, Some([5, 7, _]));
        let mut text = format!("{step}: refused with {code}");
        if let Some([class, subject, detail]) = enhanced {
            text += &format!(" {class}.{subject}.{detail}");
        }
        return match step {
            Step::Recipient | Step::Data | Step::Content if error.is_permanent() && !settings => {
                MailError::Permanent(text)
            }
            _ => MailError::Retry(text),
        };
    }
    step.unanswered(match step {
        // From the network or TLS, before anything about a mail was said: for
        // example that the certificate isn't trusted.
        Step::Connect | Step::StartTls if !error.is_response() => format!("{step}: {error}"),
        // Also when the connection ends in place of an answer.
        _ if error.is_response() => format!("{step}: no usable answer"),
        Step::SignIn if error.is_client() => format!("{step}: it asks for something unknown"),
        _ => format!("{step}: the connection broke"),
    })
}

/// The enhanced code (RFC 3463) at the start of a refusal's text, as numbers, so
/// that nothing else of the text gets any further.
fn enhanced_code(error: &Error) -> Option<[u16; 3]> {
    let text = error.source()?.to_string();
    let mut numbers = text.split_whitespace().next()?.split('.').map(|number| {
        let digits = number.len() <= 3 && number.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| number.parse().ok()).flatten()
    });
    let code = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(code)
}

/// A positive reply of the wrong class belongs to another command, so it is no
/// answer.
fn expect(step: Step, reply: &Response, severity: Severity) -> Result<(), MailError> {
    if reply.code().severity == severity {
        return Ok(());
    }
    let code = reply.code();
    Err(step.unanswered(format!("{step}: unexpected answer {code}")))
}
