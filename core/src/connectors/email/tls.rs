//! TLS plumbing for IMAP (STARTTLS, and accepting any certificate when the user asks).

use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::CryptoProvider,
    pki_types::{CertificateDer, ServerName, UnixTime},
    DigitallySignedStruct, SignatureScheme,
};
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::Arc,
};

pub(super) trait Io: Read + Write + Send {}

impl<T: Read + Write + Send> Io for T {}

/// Ask a plain connection to switch to TLS (RFC 3501 STARTTLS). Done by hand
/// because the `imap` crate only supports it with native-tls.
pub(super) fn start_tls(tcp: &mut TcpStream) -> Result<(), String> {
    fn line(tcp: &mut TcpStream) -> Result<String, String> {
        // One byte at a time so nothing after the line is consumed.
        let mut out = Vec::new();
        let mut b = [0u8; 1];
        loop {
            tcp.read_exact(&mut b)
                .map_err(|e| format!("Connection lost: {e}"))?;
            out.push(b[0]);
            if b[0] == b'\n' || out.len() > 8192 {
                return Ok(String::from_utf8_lossy(&out).trim().to_string());
            }
        }
    }
    line(tcp)?; // greeting
    tcp.write_all(b"tenkts STARTTLS\r\n")
        .map_err(|e| e.to_string())?;
    loop {
        let l = line(tcp)?;
        if let Some(rest) = l.strip_prefix("tenkts ") {
            return if rest.to_ascii_uppercase().starts_with("OK") {
                Ok(())
            } else {
                Err(format!("The server refused STARTTLS: {rest}"))
            };
        }
    }
}

/// Accepts any certificate (signatures are still checked). Used only when the
/// user turned on "Accept untrusted certificates".
#[derive(Debug)]
pub(crate) struct AcceptAny(pub(crate) Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
