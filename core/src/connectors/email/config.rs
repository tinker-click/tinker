//! The connector's settings, checked, and connecting to the servers.

use super::imap_tools::{imap_err, Session};
use super::tls::{start_tls, AcceptAny, Io};
use crate::connectors::Values;
use lettre::{
    transport::smtp::{
        authentication::Credentials,
        client::{Tls, TlsParameters},
    },
    AsyncSmtpTransport, Tokio1Executor,
};
use rustls::{pki_types::ServerName, ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::{
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
    time::Duration,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

const IO_TIMEOUT: Duration = Duration::from_secs(45);

pub(super) fn get(v: &Values, key: &str) -> String {
    v.get(key).map(|s| s.trim().to_string()).unwrap_or_default()
}

pub(super) fn is_local(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "[::1]"
    )
}

#[derive(Clone)]
pub(super) struct Cfg {
    pub(super) address: String,
    pub(super) display_name: String,
    pub(super) username: String,
    pub(super) password: String,
    pub(super) imap_host: String,
    pub(super) imap_port: u16,
    pub(super) imap_security: String,
    pub(super) smtp_host: String,
    pub(super) smtp_port: u16,
    pub(super) smtp_security: String,
    pub(super) insecure_certs: bool,
}

impl Cfg {
    pub(super) fn new(v: &Values) -> Result<Self, String> {
        let port = |key: &str, label: &str| -> Result<u16, String> {
            get(v, key)
                .parse::<u16>()
                .ok()
                .filter(|p| *p != 0)
                .ok_or_else(|| format!("{label} port must be a number between 1 and 65535."))
        };
        let address = get(v, "address");
        let username = Some(get(v, "username"))
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| address.clone());
        Ok(Self {
            display_name: get(v, "display_name"),
            username,
            password: v.get("password").cloned().unwrap_or_default(),
            imap_host: get(v, "imap_host"),
            imap_port: port("imap_port", "IMAP")?,
            imap_security: get(v, "imap_security"),
            smtp_host: get(v, "smtp_host"),
            smtp_port: port("smtp_port", "SMTP")?,
            smtp_security: get(v, "smtp_security"),
            insecure_certs: get(v, "allow_invalid_certs") == "true",
            address,
        })
    }

    fn tls_config(&self) -> Result<Arc<ClientConfig>, String> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?;
        let config = if self.insecure_certs {
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
                .with_no_client_auth()
        } else {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            builder.with_root_certificates(roots).with_no_client_auth()
        };
        Ok(Arc::new(config))
    }

    fn tls(&self, tcp: TcpStream) -> Result<Box<dyn Io>, String> {
        let name = ServerName::try_from(self.imap_host.clone())
            .map_err(|_| format!("`{}` is not a valid server name.", self.imap_host))?;
        let conn = ClientConnection::new(self.tls_config()?, name).map_err(|e| e.to_string())?;
        Ok(Box::new(StreamOwned::new(conn, tcp)))
    }

    pub(super) fn imap_session(&self) -> Result<Session, String> {
        let addr = (self.imap_host.as_str(), self.imap_port)
            .to_socket_addrs()
            .map_err(|e| format!("Can't find {}: {e}", self.imap_host))?
            .next()
            .ok_or_else(|| format!("Can't find {}.", self.imap_host))?;
        let mut tcp = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| {
            format!(
                "Can't connect to {}:{}: {e}",
                self.imap_host, self.imap_port
            )
        })?;
        tcp.set_read_timeout(Some(IO_TIMEOUT)).ok();
        tcp.set_write_timeout(Some(IO_TIMEOUT)).ok();
        let mut client = match self.imap_security.as_str() {
            "ssl" => {
                let mut c = imap::Client::new(self.tls(tcp)?);
                c.read_greeting().map_err(|e| tls_hint(imap_err(e)))?;
                c
            }
            "starttls" => {
                start_tls(&mut tcp)?;
                // No greeting follows the upgrade.
                imap::Client::new(self.tls(tcp)?)
            }
            _ => {
                if !is_local(&self.imap_host) {
                    return Err(
                        "Unencrypted IMAP is only allowed for servers on this computer.".into(),
                    );
                }
                let mut c = imap::Client::new(Box::new(tcp) as Box<dyn Io>);
                c.read_greeting().map_err(imap_err)?;
                c
            }
        };
        let _ = &mut client;
        client
            .login(&self.username, &self.password)
            .map_err(|(e, _)| format!("Login failed: {}", tls_hint(imap_err(e))))
    }

    pub(super) async fn smtp_check(&self) -> Result<(), String> {
        let t = self.smtp_transport()?;
        match tokio::time::timeout(IO_TIMEOUT, t.test_connection()).await {
            Ok(Ok(true)) => Ok(()),
            Ok(Ok(false)) => Err("The server did not accept the connection".to_string()),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("The server did not answer in time".to_string()),
        }
    }

    pub(super) fn smtp_transport(&self) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
        let params = || {
            TlsParameters::builder(self.smtp_host.clone())
                .dangerous_accept_invalid_certs(self.insecure_certs)
                .build()
                .map_err(|e| e.to_string())
        };
        let tls = match self.smtp_security.as_str() {
            "ssl" => Tls::Wrapper(params()?),
            "starttls" => Tls::Required(params()?),
            _ => {
                if !is_local(&self.smtp_host) {
                    return Err(
                        "Unencrypted SMTP is only allowed for servers on this computer.".into(),
                    );
                }
                Tls::None
            }
        };
        Ok(
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&self.smtp_host)
                .port(self.smtp_port)
                .tls(tls)
                .credentials(Credentials::new(
                    self.username.clone(),
                    self.password.clone(),
                ))
                .timeout(Some(IO_TIMEOUT))
                .build(),
        )
    }
}

fn tls_hint(msg: String) -> String {
    if msg.to_lowercase().contains("certificate") {
        format!("{msg} (If this is a server on your own computer with a self-signed certificate, turn on \"Accept untrusted certificates\".)")
    } else {
        msg
    }
}
