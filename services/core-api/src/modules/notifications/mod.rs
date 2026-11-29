//! Notifications: email behind a provider-neutral interface (NX-008).
//! The production email provider is an open decision; adapters are selected by EMAIL_PROVIDER.
use crate::config::{Config, EmailProvider};
use async_trait::async_trait;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Clone)]
pub struct Email {
    pub to: String,
    pub subject: String,
    pub text: String,
}

#[async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, email: Email) -> anyhow::Result<()>;
}

/// Logs the email (no body content that could contain tokens is logged; only to/subject).
pub struct LogMailer;

#[async_trait]
impl Mailer for LogMailer {
    async fn send(&self, email: Email) -> anyhow::Result<()> {
        tracing::info!(to = %email.to, subject = %email.subject, "email (log provider, not sent)");
        Ok(())
    }
}

/// Keeps emails in memory (tests read them back).
#[derive(Default, Clone)]
pub struct MemoryMailer {
    pub sent: Arc<Mutex<Vec<Email>>>,
}

#[async_trait]
impl Mailer for MemoryMailer {
    async fn send(&self, email: Email) -> anyhow::Result<()> {
        self.sent.lock().expect("mailer mutex").push(email);
        Ok(())
    }
}

/// Minimal plain-SMTP client for local development against mailpit (no AUTH, no TLS).
/// Refuses non-loopback hosts so it can never be pointed at a real relay by mistake.
pub struct SmtpDevMailer {
    pub host: String,
    pub port: u16,
    pub from: String,
}

#[async_trait]
impl Mailer for SmtpDevMailer {
    async fn send(&self, email: Email) -> anyhow::Result<()> {
        let loopback = matches!(self.host.as_str(), "127.0.0.1" | "localhost" | "::1" | "mailpit");
        anyhow::ensure!(loopback, "smtp_dev only talks to local mailpit");
        let stream = tokio::net::TcpStream::connect((self.host.as_str(), self.port)).await?;
        let (r, mut w) = stream.into_split();
        let mut r = BufReader::new(r);
        let mut line = String::new();
        async fn expect(
            r: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
            line: &mut String,
            code: &str,
        ) -> anyhow::Result<()> {
            loop {
                line.clear();
                r.read_line(line).await?;
                anyhow::ensure!(line.starts_with(code), "smtp: expected {code}, got {line}");
                if line.as_bytes().get(3) != Some(&b'-') {
                    return Ok(());
                }
            }
        }
        let addr = |s: &str| {
            s.rsplit('<')
                .next()
                .unwrap_or(s)
                .trim_end_matches('>')
                .trim()
                .to_string()
        };
        expect(&mut r, &mut line, "220").await?;
        w.write_all(b"EHLO nexora.local\r\n").await?;
        expect(&mut r, &mut line, "250").await?;
        w.write_all(format!("MAIL FROM:<{}>\r\n", addr(&self.from)).as_bytes())
            .await?;
        expect(&mut r, &mut line, "250").await?;
        w.write_all(format!("RCPT TO:<{}>\r\n", addr(&email.to)).as_bytes())
            .await?;
        expect(&mut r, &mut line, "250").await?;
        w.write_all(b"DATA\r\n").await?;
        expect(&mut r, &mut line, "354").await?;
        let body = email.text.replace("\n.", "\n..");
        let msg = format!(
            "From: {}\r\nTo: {}\r\nSubject: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{}\r\n.\r\n",
            self.from, email.to, email.subject, body
        );
        w.write_all(msg.as_bytes()).await?;
        expect(&mut r, &mut line, "250").await?;
        w.write_all(b"QUIT\r\n").await?;
        Ok(())
    }
}

pub fn mailer_from_config(cfg: &Config) -> (Arc<dyn Mailer>, Option<MemoryMailer>) {
    match &cfg.email_provider {
        EmailProvider::Log => (Arc::new(LogMailer), None),
        EmailProvider::Memory => {
            let m = MemoryMailer::default();
            (Arc::new(m.clone()), Some(m))
        }
        EmailProvider::SmtpDev { host, port } => (
            Arc::new(SmtpDevMailer {
                host: host.clone(),
                port: *port,
                from: cfg.email_from.clone(),
            }),
            None,
        ),
    }
}
