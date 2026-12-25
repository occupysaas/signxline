//! An SMTP server in this process that follows a script.

#![allow(dead_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use signxline_mail::{Driver, EmailConfig, SmtpMailer, SmtpOptions, Tls};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

pub const HANG_UP: &str = "hang up";

/// How the server behaves.
#[derive(Clone)]
pub struct Script {
    pub tls: Tls,
    /// Offers STARTTLS (with `Tls::StartTls`).
    pub offers_starttls: bool,
    /// The name in the certificate.
    pub name: &'static str,
    /// Answers in place of the usual ones, by command; `.` is the end of the
    /// mail and `greeting` the first line. An empty answer is none at all, and
    /// [`HANG_UP`] ends the connection.
    pub replies: HashMap<&'static str, &'static str>,
}

impl Script {
    pub fn new(tls: Tls) -> Script {
        Script {
            tls,
            offers_starttls: true,
            name: "127.0.0.1",
            replies: HashMap::new(),
        }
    }

    pub fn reply(mut self, command: &'static str, reply: &'static str) -> Script {
        self.replies.insert(command, reply);
        self
    }
}

#[derive(Clone, Default)]
pub struct Seen {
    /// Each line, with whether it came over TLS.
    pub lines: Vec<(bool, String)>,
    pub mails: Vec<String>,
}

pub struct Server {
    pub addr: SocketAddr,
    pub root: Vec<u8>,
    pub seen: Arc<Mutex<Seen>>,
}

impl Server {
    pub async fn start(script: Script) -> Server {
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

    pub fn config(&self, tls: Tls) -> EmailConfig {
        EmailConfig {
            driver: Driver::Smtp,
            from: Some("signxline <sign@example.test>".to_owned()),
            host: Some(self.addr.ip().to_string()),
            port: Some(self.addr.port()),
            tls,
            ..EmailConfig::dev()
        }
    }

    pub fn options(&self) -> SmtpOptions {
        SmtpOptions {
            extra_root: Some(self.root.clone()),
            ..SmtpOptions::default()
        }
    }

    pub fn mailer(&self, tls: Tls) -> SmtpMailer {
        SmtpMailer::new(&self.config(tls), self.options()).unwrap()
    }

    pub fn seen(&self) -> Seen {
        self.seen.lock().unwrap().clone()
    }

    pub fn got(&self, command: &str) -> bool {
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
