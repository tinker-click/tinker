//! The mail the server sends for people (Share > Send by email…), over SMTP. It goes
//! out from the server's own address (`TENKTS_SERVER_MAIL_FROM`) in the sender's
//! name, with their address as Reply-To, so answers reach them and not the server.
//! Each message is also kept in the database (see `Auth::reserve_email`).

use lettre::{
    message::{header::ContentType, Mailbox},
    transport::smtp::{
        authentication::Credentials,
        client::{Tls, TlsParameters},
    },
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};
use std::time::Duration;
use tenkts_store::api::AuthUser;

/// Most addresses one message may go to.
pub const MAX_RECIPIENTS: usize = 10;
const MAX_SUBJECT: usize = 200;
pub const MAX_BODY: usize = 5000;
const TIMEOUT: Duration = Duration::from_secs(30);

/// How the connection to the SMTP server is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// TLS from the start (usually port 465).
    Ssl,
    /// Plain first, then STARTTLS, which must succeed (usually port 587).
    StartTls,
    /// No encryption: only for a relay on this machine.
    None,
}

impl Security {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "ssl" | "tls" => Some(Security::Ssl),
            "starttls" => Some(Security::StartTls),
            "none" => Some(Security::None),
            _ => None,
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Security::Ssl => 465,
            Security::StartTls => 587,
            Security::None => 25,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Security::Ssl => "ssl",
            Security::StartTls => "starttls",
            Security::None => "none",
        }
    }
}

/// The SMTP server the mail goes through (`TENKTS_SERVER_SMTP_*`).
#[derive(Debug, Clone)]
pub struct MailSettings {
    pub host: String,
    pub port: u16,
    pub security: Security,
    /// Empty: the SMTP server takes mail without signing in (a local relay).
    pub user: String,
    pub password: String,
    /// The server's own address, e.g. `Tinker <no-reply@example.com>`.
    pub from: String,
    /// Most messages one account may send in 24 hours.
    pub daily_limit: i64,
}

fn is_local(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

/// A message someone asked the server to send, checked.
pub struct Outgoing {
    pub to: Vec<Mailbox>,
    pub subject: String,
    pub body: String,
}

impl Outgoing {
    pub fn check(to: &[String], subject: &str, body: &str) -> Result<Self, String> {
        let to = to
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| {
                s.parse::<Mailbox>()
                    .map_err(|_| format!("{s} is not an email address."))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if to.is_empty() {
            return Err("Write the email address of the person to send it to.".into());
        }
        if to.len() > MAX_RECIPIENTS {
            return Err(format!(
                "Send it to at most {MAX_RECIPIENTS} addresses at a time."
            ));
        }
        let subject = subject.trim();
        if subject.is_empty() {
            return Err("Write a subject.".into());
        }
        if subject.contains(['\r', '\n']) || subject.chars().count() > MAX_SUBJECT {
            return Err(format!(
                "The subject must be one line of at most {MAX_SUBJECT} characters."
            ));
        }
        if body.trim().is_empty() {
            return Err("Write a message.".into());
        }
        if body.chars().count() > MAX_BODY {
            return Err(format!(
                "The message must be at most {MAX_BODY} characters."
            ));
        }
        Ok(Outgoing {
            to,
            subject: subject.to_string(),
            body: body.replace("\r\n", "\n"),
        })
    }

    /// The addresses, one string, as kept in the database.
    pub fn recipients(&self) -> String {
        self.to
            .iter()
            .map(|m| m.email.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    settings: MailSettings,
}

impl Mailer {
    pub fn new(settings: MailSettings) -> anyhow::Result<Self> {
        let from: Mailbox = settings.from.parse().map_err(|_| {
            anyhow::anyhow!(
                "the From address is not an email address like Tinker <no-reply@example.com>"
            )
        })?;
        let params = || TlsParameters::new(settings.host.clone());
        let tls = match settings.security {
            Security::Ssl => Tls::Wrapper(params()?),
            Security::StartTls => Tls::Required(params()?),
            Security::None if is_local(&settings.host) => Tls::None,
            Security::None => anyhow::bail!(
                "no encryption (none) is only for a relay on this machine (localhost); use ssl or starttls"
            ),
        };
        let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&settings.host)
            .port(settings.port)
            .tls(tls)
            .timeout(Some(TIMEOUT));
        if !settings.user.is_empty() {
            builder = builder.credentials(Credentials::new(
                settings.user.clone(),
                settings.password.clone(),
            ));
        }
        Ok(Mailer {
            transport: builder.build(),
            from,
            settings,
        })
    }

    pub fn settings(&self) -> &MailSettings {
        &self.settings
    }

    /// Reach the SMTP server and sign in, to say at startup when the settings are wrong.
    pub async fn check(&self) -> Result<(), String> {
        match self.transport.test_connection().await {
            Ok(true) => Ok(()),
            Ok(false) => Err("the SMTP server did not answer".into()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Send a message of the server's own, from its own address and name.
    pub async fn send_notice(&self, to: &str, subject: &str, body: &str) -> Result<(), String> {
        let to: Mailbox = to
            .parse()
            .map_err(|_| format!("{to} is not an email address."))?;
        let message = Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(subject)
            .header(ContentType::TEXT_PLAIN)
            .body(body.to_string())
            .map_err(|e| e.to_string())?;
        self.transport
            .send(message)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Send `mail` for `sender`: from the server's address in their name, replies to them.
    pub async fn send(&self, sender: &AuthUser, mail: &Outgoing) -> Result<(), String> {
        let name = if sender.name.trim().is_empty() {
            sender.email.clone()
        } else {
            sender.name.trim().to_string()
        };
        let site = self.from.name.as_deref().unwrap_or("Tinker");
        let from = Mailbox::new(Some(format!("{name} via {site}")), self.from.email.clone());
        let reply_to: Mailbox = sender
            .email
            .parse()
            .map_err(|_| "Your account has no valid email address to answer to.".to_string())?;
        let mut b = Message::builder()
            .from(from)
            .reply_to(reply_to)
            .subject(mail.subject.as_str())
            .header(ContentType::TEXT_PLAIN);
        for m in &mail.to {
            b = b.to(m.clone());
        }
        let message = b.body(mail.body.clone()).map_err(|e| e.to_string())?;
        self.transport.send(message).await.map(|_| ()).map_err(|e| {
            if e.is_permanent() {
                format!("The mail server refused the message: {e}")
            } else {
                format!("The message could not be sent now; try again later. ({e})")
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_message() {
        let to = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(Outgoing::check(&to(&[]), "Hi", "Body").is_err());
        assert!(Outgoing::check(&to(&["nope"]), "Hi", "Body").is_err());
        assert!(Outgoing::check(&to(&["a@b.com"]), "", "Body").is_err());
        assert!(Outgoing::check(&to(&["a@b.com"]), "Hi\r\nBcc: x@y.z", "Body").is_err());
        assert!(Outgoing::check(&to(&["a@b.com"]), "Hi", "  ").is_err());
        let many: Vec<String> = (0..=MAX_RECIPIENTS)
            .map(|i| format!("p{i}@b.com"))
            .collect();
        assert!(Outgoing::check(&many, "Hi", "Body").is_err());
        let ok = Outgoing::check(&to(&["a@b.com", " c@d.org "]), " Hi ", "Line\r\nTwo").unwrap();
        assert_eq!(ok.recipients(), "a@b.com, c@d.org");
        assert_eq!(ok.subject, "Hi");
        assert_eq!(ok.body, "Line\nTwo");
    }

    #[test]
    fn plain_smtp_only_on_this_machine() {
        let settings = |host: &str| MailSettings {
            host: host.into(),
            port: 25,
            security: Security::None,
            user: String::new(),
            password: String::new(),
            from: "Tinker <no-reply@example.com>".into(),
            daily_limit: 50,
        };
        assert!(Mailer::new(settings("localhost")).is_ok());
        assert!(Mailer::new(settings("smtp.example.com")).is_err());
        let mut bad_from = settings("localhost");
        bad_from.from = "not an address".into();
        assert!(Mailer::new(bad_from).is_err());
    }
}
