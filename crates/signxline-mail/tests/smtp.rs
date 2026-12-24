//! The SMTP driver against a server in this process.

mod common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::Eml;
use signxline_core::Secret;
use signxline_core::mail::MailKind;
use signxline_mail::{
    Driver, EmailConfig, MailError, Mailer, Message, SmtpMailer, SmtpOptions, Tls, Vars, render,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

const HANG_UP: &str = "hang up";

/// How the server behaves.
#[derive(Clone)]
struct Script {
    tls: Tls,
    /// Offers STARTTLS (with `Tls::StartTls`).
    offers_starttls: bool,
    /// The name in the certificate.
    name: &'static str,
    /// Answers in place of the usual ones, by command; `.` is the end of the
    /// mail and `greeting` the first line. An empty answer is none at all, and
    /// [`HANG_UP`] ends the connection.
    replies: HashMap<&'static str, &'static str>,
}

impl Script {
    fn new(tls: Tls) -> Script {
        Script {
            tls,
            offers_starttls: true,
            name: "127.0.0.1",
            replies: HashMap::new(),
        }
    }

    fn reply(mut self, command: &'static str, reply: &'static str) -> Script {
        self.replies.insert(command, reply);
        self
    }
}

#[derive(Clone, Default)]
struct Seen {
    /// Each line, with whether it came over TLS.
    lines: Vec<(bool, String)>,
    mails: Vec<String>,
}

struct Server {
    addr: SocketAddr,
    root: Vec<u8>,
    seen: Arc<Mutex<Seen>>,
}

impl Server {
    async fn start(script: Script) -> Server {
        let certified = rcgen::generate_simple_self_signed(vec![script.name.to_owned()]).unwrap();
        let root = certified.cert.der().to_vec();
        let key = rustls::pki_types::PrivateKeyDer::try_from(certified.signing_key.serialize_der());
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![root.clone().into()], key.unwrap())
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let shared = seen.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let (script, acceptor, seen) = (script.clone(), acceptor.clone(), shared.clone());
                tokio::spawn(async move {
                    // A failed handshake ends the connection.
                    if script.tls == Tls::Implicit {
                        if let Ok(tls) = acceptor.accept(tcp).await {
                            talk(tls, &script, true, true, &seen).await;
                        }
                    } else if let Some(tcp) = talk(tcp, &script, false, true, &seen).await
                        && let Ok(tls) = acceptor.accept(tcp).await
                    {
                        talk(tls, &script, true, false, &seen).await;
                    }
                });
            }
        });
        Server { addr, root, seen }
    }

    fn config(&self, tls: Tls) -> EmailConfig {
        EmailConfig {
            driver: Driver::Smtp,
            from: Some("signxline <sign@example.test>".to_owned()),
            host: Some(self.addr.ip().to_string()),
            port: Some(self.addr.port()),
            tls,
            ..EmailConfig::dev()
        }
    }

    fn options(&self) -> SmtpOptions {
        SmtpOptions {
            extra_root: Some(self.root.clone()),
            ..SmtpOptions::default()
        }
    }

    fn mailer(&self, tls: Tls) -> SmtpMailer {
        SmtpMailer::new(&self.config(tls), self.options()).unwrap()
    }

    fn seen(&self) -> Seen {
        self.seen.lock().unwrap().clone()
    }

    fn got(&self, command: &str) -> bool {
        let seen = self.seen();
        seen.lines.iter().any(|(_, line)| line.starts_with(command))
    }
}

/// One conversation. Returns the stream when TLS is to start.
async fn talk<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    script: &Script,
    encrypted: bool,
    greet: bool,
    seen: &Mutex<Seen>,
) -> Option<S> {
    let mut stream = BufReader::new(stream);
    let answer = |command: &str, usual: &str| {
        let reply = script.replies.get(command).copied().unwrap_or(usual);
        (!reply.is_empty()).then(|| format!("{reply}\r\n"))
    };
    if greet && let Some(greeting) = answer("greeting", "220 test ESMTP") {
        stream.write_all(greeting.as_bytes()).await.ok()?;
    }
    let mut in_mail: Option<String> = None;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).await.ok()? == 0 {
            return None;
        }
        let reply = if let Some(mail) = &mut in_mail {
            if line != ".\r\n" {
                mail.push_str(line.strip_prefix('.').unwrap_or(&line));
                continue;
            }
            seen.lock().unwrap().mails.extend(in_mail.take());
            answer(".", "250 stored")
        } else {
            let line = line.trim_end().to_owned();
            seen.lock().unwrap().lines.push((encrypted, line.clone()));
            match line.split([' ', ':']).next().unwrap() {
                "EHLO" => {
                    let starttls = script.tls == Tls::StartTls && script.offers_starttls;
                    let extension = match (encrypted, starttls) {
                        (false, true) => "250-STARTTLS\r\n",
                        _ => "",
                    };
                    let usual = format!("250-test\r\n{extension}250 AUTH PLAIN LOGIN");
                    answer("EHLO", &usual)
                }
                "STARTTLS" => {
                    let reply = answer("STARTTLS", "220 go")?;
                    stream.write_all(reply.as_bytes()).await.ok()?;
                    return reply.starts_with('2').then(|| stream.into_inner());
                }
                "AUTH" => answer("AUTH", "235 ok"),
                "MAIL" => answer("MAIL", "250 ok"),
                "RCPT" => answer("RCPT", "250 ok"),
                "DATA" => {
                    let reply = answer("DATA", "354 go");
                    if reply.as_ref().is_some_and(|r| r.starts_with('3')) {
                        in_mail = Some(String::new());
                    }
                    reply
                }
                "QUIT" => answer("QUIT", "221 bye"),
                _ => answer("other", "500 what"),
            }
        };
        if let Some(reply) = reply {
            if reply.starts_with(HANG_UP) {
                return None;
            }
            stream.write_all(reply.as_bytes()).await.ok()?;
        }
    }
}

const LINK: &str = "https://sign.example.test/s/dG9rZW4";

fn message() -> Message {
    let vars = Vars {
        account: "Hill Farm",
        sender: "Ana Reyes",
        recipient: "Ben Okoro",
        subject: "Lease 2027",
        body: "Please sign by Friday.\n.\nA line with a dot alone doesn't end the mail.",
        link: Some(LINK),
        reason: None,
    };
    let id = "4f9c@example.test".to_owned();
    render(MailKind::Invitation, ("ben@example.test", "Ben"), &vars, id)
}

/// Nothing of the mail, whatever the server says.
fn assert_says_nothing(error: &MailError) {
    let shown = format!("{error} {error:?}");
    for secret in ["ben@", "Ben", "Lease", "Friday", "dG9rZW4", "hunter2"] {
        assert!(!shown.contains(secret), "{shown}");
    }
}

#[tokio::test]
async fn sends_over_tls() {
    for tls in [Tls::StartTls, Tls::Implicit] {
        let server = Server::start(Script::new(tls)).await;
        let config = EmailConfig {
            user: Some("app".to_owned()),
            password: Some(Secret("hunter2".to_owned())),
            ..server.config(tls)
        };
        let mailer = SmtpMailer::new(&config, server.options()).unwrap();
        let message = message();
        mailer.send(&message).await.unwrap();

        let seen = server.seen();
        let plain: Vec<_> = seen.lines.iter().filter(|(tls, _)| !tls).collect();
        match tls {
            // Before TLS, only the two commands that lead to it.
            Tls::StartTls => {
                assert_eq!(plain.len(), 2, "{plain:?}");
                assert_eq!(plain[0].1, "EHLO example.test");
                assert_eq!(plain[1].1, "STARTTLS");
            }
            _ => assert!(plain.is_empty(), "{plain:?}"),
        }
        assert!(server.got("AUTH PLAIN "));
        assert!(server.got("MAIL FROM:<sign@example.test>"));
        assert!(server.got("RCPT TO:<ben@example.test>"));
        assert_eq!(seen.mails.len(), 1);
        let eml = Eml::parse(&seen.mails[0]);
        assert_eq!(eml.header("message-id"), "<4f9c@example.test>");
        assert_eq!(eml.part("text/plain").trim_end(), message.text.trim_end());
    }
}

#[tokio::test]
async fn sends_plain_to_loopback() {
    let server = Server::start(Script::new(Tls::None)).await;
    server.mailer(Tls::None).send(&message()).await.unwrap();
    assert_eq!(server.seen().mails.len(), 1);
    // Without a user there is no sign-in.
    assert!(!server.got("AUTH"));
}

#[tokio::test]
async fn a_server_without_starttls_gets_nothing() {
    let script = Script {
        offers_starttls: false,
        ..Script::new(Tls::StartTls)
    };
    for script in [
        script,
        Script::new(Tls::StartTls).reply("STARTTLS", "454 not now"),
        Script::new(Tls::StartTls).reply("STARTTLS", "502 no"),
    ] {
        let server = Server::start(script).await;
        let config = EmailConfig {
            user: Some("app".to_owned()),
            password: Some(Secret("hunter2".to_owned())),
            ..server.config(Tls::StartTls)
        };
        let mailer = SmtpMailer::new(&config, server.options()).unwrap();
        let error = mailer.send(&message()).await.unwrap_err();
        assert!(matches!(error, MailError::Retry(_)), "{error:?}");
        assert!(!server.got("MAIL") && !server.got("AUTH"));
    }
}

#[tokio::test]
async fn the_certificate_is_checked() {
    for tls in [Tls::StartTls, Tls::Implicit] {
        // For another name.
        let script = Script {
            name: "other.example.test",
            ..Script::new(tls)
        };
        let server = Server::start(script).await;
        let error = server.mailer(tls).send(&message()).await.unwrap_err();
        assert!(matches!(error, MailError::Retry(_)), "{error:?}");
        assert!(!server.got("MAIL"));

        // From an authority that isn't trusted.
        let server = Server::start(Script::new(tls)).await;
        let mailer = SmtpMailer::new(&server.config(tls), SmtpOptions::default()).unwrap();
        let error = mailer.send(&message()).await.unwrap_err();
        assert!(matches!(error, MailError::Retry(_)), "{error:?}");
        // Whoever runs the server can see what to do.
        assert!(error.to_string().contains("UnknownIssuer"), "{error}");
        assert!(!server.got("MAIL"));
    }
}

#[tokio::test]
async fn replies_decide_about_a_retry() {
    const ECHO_4: &str = "451 ben@example.test Lease https://sign.example.test/s/dG9rZW4";
    const ECHO_5: &str = "550 5.1.1 <ben@example.test>: Ben unknown, Lease, hunter2";
    for (command, reply, permanent) in [
        ("greeting", ECHO_4, false),
        // About the server or the settings, not about this mail.
        ("greeting", ECHO_5, false),
        ("EHLO", ECHO_5, false),
        ("AUTH", ECHO_5, false),
        ("MAIL", ECHO_4, false),
        ("MAIL", ECHO_5, false),
        ("RCPT", ECHO_4, false),
        ("RCPT", ECHO_5, true),
        ("DATA", ECHO_4, false),
        ("DATA", ECHO_5, true),
        (".", ECHO_4, false),
        (".", ECHO_5, true),
        // About the settings after all: many servers hold a refusal of the
        // client or the sender back until here.
        (
            "RCPT",
            "554 5.7.1 <ben@example.test>: Relay access denied",
            false,
        ),
        (
            "RCPT",
            "553 5.7.1 <ben@example.test>: not owned by user",
            false,
        ),
        ("RCPT", "530 Ben, sign in first", false),
        ("RCPT", "535 Ben, sign in first", false),
        ("DATA", "530 5.7.0 Ben, sign in first", false),
        (
            ".",
            "550-5.7.26 Lease isn't\r\n550 5.7.26 authenticated",
            false,
        ),
        (".", "554 5.7.1", false),
        // Without a code that says so, and with others, it is this mail.
        ("RCPT", "553 ben@example.test", true),
        ("RCPT", "553 5.1.3 ben@example.test", true),
        ("RCPT", "550 ben@example.test 5.7.1", true),
        ("RCPT", "550 5.7.1.8 ben@example.test", true),
        ("RCPT", "550 5.70.1 ben@example.test", true),
        (".", "552 5.3.4 Lease is too big", true),
        // Answers that don't fit the command.
        ("RCPT", "354 ben@example.test", false),
        ("DATA", "250 ben@example.test", false),
        (".", "354 ben@example.test", false),
        ("RCPT", "ben@example.test", false),
    ] {
        let server = Server::start(Script::new(Tls::None).reply(command, reply)).await;
        let config = EmailConfig {
            user: Some("app".to_owned()),
            password: Some(Secret("hunter2".to_owned())),
            ..server.config(Tls::None)
        };
        let mailer = SmtpMailer::new(&config, server.options()).unwrap();
        let error = mailer.send(&message()).await.unwrap_err();
        assert_eq!(
            matches!(error, MailError::Permanent(_)),
            permanent,
            "{command} {reply}: {error:?}"
        );
        if [ECHO_4, ECHO_5].contains(&reply) {
            assert!(
                error.to_string().contains(&reply[..3]),
                "{command}: {error}"
            );
        }
        assert_says_nothing(&error);
    }

    // The digits of the enhanced code help whoever has to put it right.
    let script = Script::new(Tls::None).reply("RCPT", "554 5.7.1 Relay access denied");
    let server = Server::start(script).await;
    let error = server.mailer(Tls::None).send(&message()).await.unwrap_err();
    assert!(error.to_string().ends_with("554 5.7.1"), "{error}");
}

#[tokio::test]
async fn a_failed_sign_in_says_why() {
    let ehlo = "250-test\r\n250 AUTH";
    for (ehlo, auth, no_mechanism) in [
        ("250 test", "235 ok", true),
        ("250-test\r\n250 AUTH CRAM-MD5", "235 ok", true),
        // PLAIN and LOGIN are there, but the server asks something else.
        (&format!("{ehlo} PLAIN"), "334 aGVsbG8=", false),
        (&format!("{ehlo} LOGIN"), "334 aGVsbG8=", false),
    ] {
        let ehlo: &'static str = ehlo.to_owned().leak();
        let script = Script::new(Tls::None).reply("EHLO", ehlo);
        let server = Server::start(script.reply("AUTH", auth)).await;
        let config = EmailConfig {
            user: Some("app".to_owned()),
            password: Some(Secret("hunter2".to_owned())),
            ..server.config(Tls::None)
        };
        let mailer = SmtpMailer::new(&config, server.options()).unwrap();
        let error = mailer.send(&message()).await.unwrap_err();
        assert!(matches!(error, MailError::Retry(_)), "{error:?}");
        let says_so = error.to_string().contains("neither PLAIN nor LOGIN");
        assert_eq!(says_so, no_mechanism, "{ehlo}: {error}");
        assert!(!server.got("MAIL"));
    }
}

/// Nobody knows then whether the server kept the mail, so it goes again.
#[tokio::test]
async fn a_connection_lost_after_the_content_is_a_retry() {
    let server = Server::start(Script::new(Tls::None).reply(".", HANG_UP)).await;
    let error = server.mailer(Tls::None).send(&message()).await.unwrap_err();
    assert!(matches!(error, MailError::Retry(_)), "{error:?}");
    assert_eq!(server.seen().mails.len(), 1);
}

#[tokio::test]
async fn a_silent_server_is_given_up() {
    for command in ["greeting", "EHLO", "AUTH", "MAIL", "RCPT", "DATA", "."] {
        let server = Server::start(Script::new(Tls::None).reply(command, "")).await;
        let config = EmailConfig {
            user: Some("app".to_owned()),
            password: Some(Secret("hunter2".to_owned())),
            ..server.config(Tls::None)
        };
        // Long enough for the steps before, on a busy machine.
        let limit = Duration::from_millis(500);
        let options = SmtpOptions {
            connect_timeout: limit,
            command_timeout: limit,
            content_timeout: limit,
            ..server.options()
        };
        let mailer = SmtpMailer::new(&config, options).unwrap();
        let sent = tokio::time::timeout(Duration::from_secs(20), mailer.send(&message())).await;
        let error = sent.expect("the mailer's own limit").unwrap_err();
        assert!(matches!(error, MailError::Retry(_)), "{command}: {error:?}");
        assert!(
            error.to_string().contains("no answer"),
            "{command}: {error}"
        );
    }
}

/// The mail is with the server by then: an error would send it again.
#[tokio::test]
async fn the_goodbye_does_not_matter() {
    for reply in ["500 no", "421 gone"] {
        let server = Server::start(Script::new(Tls::None).reply("QUIT", reply)).await;
        server.mailer(Tls::None).send(&message()).await.unwrap();
        assert!(server.got("QUIT"));
    }
}

#[tokio::test]
async fn no_server_is_a_retry() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let server = Server::start(Script::new(Tls::None)).await;
    let config = EmailConfig {
        port: Some(port),
        ..server.config(Tls::None)
    };
    let mailer = SmtpMailer::new(&config, SmtpOptions::default()).unwrap();
    let error = mailer.send(&message()).await.unwrap_err();
    assert!(matches!(error, MailError::Retry(_)), "{error:?}");
}

#[tokio::test]
async fn an_address_the_server_cannot_take_is_permanent() {
    let server = Server::start(Script::new(Tls::None)).await;
    let mut message = message();
    message.to = "bén@example.test".to_owned();
    let error = server.mailer(Tls::None).send(&message).await.unwrap_err();
    assert!(matches!(error, MailError::Permanent(_)), "{error:?}");
    assert!(!server.got("MAIL"));
}

/// Every server takes a domain in its ASCII form.
#[tokio::test]
async fn a_domain_outside_ascii_is_converted() {
    let server = Server::start(Script::new(Tls::None)).await;
    let mut message = message();
    message.to = "ben@münchen.example".to_owned();
    server.mailer(Tls::None).send(&message).await.unwrap();
    assert!(server.got("RCPT TO:<ben@xn--mnchen-3ya.example>"));
    assert!(!server.got("MAIL FROM:<sign@example.test> SMTPUTF8"));
    let eml = Eml::parse(&server.seen().mails[0]);
    assert!(eml.header("to").contains("<ben@xn--mnchen-3ya.example>"));
}
