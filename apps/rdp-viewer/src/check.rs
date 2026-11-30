//! Pre-connection security check (`nexdesk-rdp --check host[:port]`).
//!
//! Without signing in, asks the server which security it offers and looks at its certificate:
//! 1. RDP security negotiation (X.224): what it picks when NLA, TLS and HYBRID_EX are offered,
//!    whether it insists on NLA, and whether it still accepts legacy "RDP security";
//! 2. a TLS handshake: protocol version, certificate subject/issuer, validity, key size,
//!    SHA-256 fingerprint and whether it matches the pinned one.
//!
//! Only this computer's own connection is tested; nothing is sent beyond the handshake, and no
//! credentials are used. Output: one finding per line, `LEVEL<TAB>title<TAB>detail`, where
//! LEVEL is OK, WARN, BAD or INFO (read by the manager).
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ironrdp_tls::rustls_crate as rustls;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

const TIMEOUT: Duration = Duration::from_secs(6);

const PROTO_RDP: u32 = 0;
const PROTO_SSL: u32 = 1;
const PROTO_HYBRID: u32 = 2;
const PROTO_HYBRID_EX: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Bad,
    Info,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Ok => "OK",
            Level::Warn => "WARN",
            Level::Bad => "BAD",
            Level::Info => "INFO",
        }
    }
}

pub struct Finding {
    pub level: Level,
    pub title: String,
    pub detail: String,
}

fn f(level: Level, title: impl Into<String>, detail: impl Into<String>) -> Finding {
    Finding {
        level,
        title: title.into(),
        detail: detail.into(),
    }
}

/// Answer to an X.224 Connection Request.
#[derive(Debug, PartialEq, Eq)]
enum Neg {
    /// Server picked this protocol.
    Selected(u32),
    /// RDP_NEG_FAILURE with this code.
    Failure(u32),
    /// Old server without negotiation (legacy RDP security only).
    NoNegotiation,
}

fn connection_request(protocols: u32) -> Vec<u8> {
    let mut v = vec![0x03, 0x00, 0x00, 19, 14, 0xE0, 0, 0, 0, 0, 0];
    v.extend_from_slice(&[0x01, 0x00, 0x08, 0x00]);
    v.extend_from_slice(&protocols.to_le_bytes());
    v
}

fn parse_confirm(buf: &[u8]) -> Result<Neg, String> {
    if buf.len() < 11 || buf[0] != 3 {
        return Err(
            "the answer is not an RDP connection confirm (is this port really RDP?)".into(),
        );
    }
    let len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    if buf[5] & 0xF0 != 0xD0 {
        return Err("unexpected X.224 answer (not a connection confirm)".into());
    }
    if len < 19 || buf.len() < 19 {
        return Ok(Neg::NoNegotiation);
    }
    let code = u32::from_le_bytes([buf[15], buf[16], buf[17], buf[18]]);
    match buf[11] {
        0x02 => Ok(Neg::Selected(code)),
        0x03 => Ok(Neg::Failure(code)),
        _ => Ok(Neg::NoNegotiation),
    }
}

fn connect(addr: &std::net::SocketAddr) -> Result<TcpStream, String> {
    let s = TcpStream::connect_timeout(addr, TIMEOUT).map_err(|e| e.to_string())?;
    let _ = s.set_read_timeout(Some(TIMEOUT));
    let _ = s.set_write_timeout(Some(TIMEOUT));
    let _ = s.set_nodelay(true);
    Ok(s)
}

/// Send one Connection Request offering `protocols`; returns the stream (positioned after the
/// confirm) and the answer.
fn negotiate(addr: &std::net::SocketAddr, protocols: u32) -> Result<(TcpStream, Neg), String> {
    let mut s = connect(addr)?;
    s.write_all(&connection_request(protocols))
        .map_err(|e| e.to_string())?;
    let mut head = [0u8; 4];
    s.read_exact(&mut head)
        .map_err(|e| format!("no answer to the RDP greeting: {e}"))?;
    let len = u16::from_be_bytes([head[2], head[3]]) as usize;
    if !(7..=512).contains(&len) {
        return Err("the answer is not RDP (is this port really Remote Desktop?)".into());
    }
    let mut rest = vec![0u8; len - 4];
    s.read_exact(&mut rest).map_err(|e| e.to_string())?;
    let mut all = head.to_vec();
    all.extend(rest);
    Ok((s, parse_confirm(&all)?))
}

/// Accepts any certificate but keeps the chain, so it can be inspected (never used to log in).
#[derive(Debug)]
struct Capture {
    chain: Mutex<Vec<Vec<u8>>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for Capture {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Ok(mut c) = self.chain.lock() {
            c.push(end_entity.as_ref().to_vec());
        }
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
            &self.provider.signature_verification_algorithms,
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
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// TLS handshake on an already negotiated stream: (version, end-entity certificate DER).
fn tls_probe(stream: TcpStream, host: &str) -> Result<(String, Vec<u8>), String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let capture = Arc::new(Capture {
        chain: Mutex::new(Vec::new()),
        provider: provider.clone(),
    });
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(capture.clone())
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_string())
        .unwrap_or_else(|_| ServerName::try_from("rdp.invalid").expect("valid name"));
    let conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    let mut tls = rustls::StreamOwned::new(conn, stream);
    while tls.conn.is_handshaking() {
        tls.conn
            .complete_io(&mut tls.sock)
            .map_err(|e| format!("TLS handshake failed: {e}"))?;
    }
    let version = match tls.conn.protocol_version() {
        Some(rustls::ProtocolVersion::TLSv1_3) => "TLS 1.3",
        Some(rustls::ProtocolVersion::TLSv1_2) => "TLS 1.2",
        _ => "older TLS",
    }
    .to_string();
    let cert = capture
        .chain
        .lock()
        .ok()
        .and_then(|c| c.first().cloned())
        .ok_or("the server sent no certificate")?;
    Ok((version, cert))
}

fn cert_findings(der: &[u8], host: &str, port: u16, out: &mut Vec<Finding>) {
    use x509_cert::der::Decode;
    let fp = nexdesk_core::knownhosts::fingerprint_string(&Sha256::digest(der));
    let Ok(cert) = x509_cert::Certificate::from_der(der) else {
        out.push(f(Level::Warn, "Certificate", "could not be read"));
        return;
    };
    let tbs = cert.tbs_certificate();
    let subject = tbs.subject().to_string();
    let issuer = tbs.issuer().to_string();
    out.push(f(Level::Info, "Certificate subject", subject.clone()));
    if subject == issuer {
        out.push(f(
            Level::Info,
            "Self-signed certificate",
            "Normal for RDP. NexDesk pins it on first connect and warns if it ever changes.",
        ));
    } else {
        out.push(f(Level::Info, "Issued by", issuer));
    }
    // validity
    let now = std::time::SystemTime::now();
    let not_after = tbs.validity().not_after.to_system_time();
    let not_before = tbs.validity().not_before.to_system_time();
    let days = |t: std::time::SystemTime| -> i64 {
        match t.duration_since(now) {
            Ok(d) => (d.as_secs() / 86_400) as i64,
            Err(e) => -((e.duration().as_secs() / 86_400) as i64),
        }
    };
    let left = days(not_after);
    if days(not_before) > 0 {
        out.push(f(
            Level::Bad,
            "Certificate not valid yet",
            "check the clocks of both computers",
        ));
    } else if left < 0 {
        out.push(f(
            Level::Bad,
            "Certificate expired",
            format!("{} days ago. Renew it on the server.", -left),
        ));
    } else if left < 30 {
        out.push(f(
            Level::Warn,
            "Certificate expires soon",
            format!("in {left} days"),
        ));
    } else {
        out.push(f(
            Level::Ok,
            "Certificate valid",
            format!("for {left} more days"),
        ));
    }
    // key
    let spki = tbs.subject_public_key_info();
    let alg = spki.algorithm.oid.to_string();
    let key_bytes = spki.subject_public_key.raw_bytes();
    if alg == "1.2.840.113549.1.1.1" {
        let bits = rsa_bits(key_bytes).unwrap_or(0);
        let level = if bits >= 2048 { Level::Ok } else { Level::Bad };
        out.push(f(level, "Key", format!("RSA {bits} bits")));
    } else if alg == "1.2.840.10045.2.1" {
        out.push(f(Level::Ok, "Key", "Elliptic curve (ECDSA)"));
    } else {
        out.push(f(Level::Info, "Key", alg));
    }
    // signature algorithm
    let sig = cert.signature_algorithm().oid.to_string();
    if sig == "1.2.840.113549.1.1.5" || sig == "1.2.840.113549.1.1.4" {
        out.push(f(
            Level::Bad,
            "Weak signature",
            "SHA-1 or MD5: replace the certificate",
        ));
    }
    // pin
    let known = nexdesk_core::knownhosts::default_path()
        .map(|p| nexdesk_core::knownhosts::KnownHosts::load(&p))
        .unwrap_or_else(nexdesk_core::knownhosts::KnownHosts::in_memory);
    let key = nexdesk_core::knownhosts::host_key(host, port);
    match known.lookup(&key, &fp) {
        nexdesk_core::knownhosts::Lookup::Match => {
            out.push(f(Level::Ok, "Matches the pinned certificate", fp))
        }
        nexdesk_core::knownhosts::Lookup::Unknown => out.push(f(
            Level::Info,
            "Not pinned yet",
            format!("NexDesk will ask you to confirm it on first connect: {fp}"),
        )),
        _ => out.push(f(
            Level::Bad,
            "DIFFERENT from the pinned certificate",
            format!(
                "Now {fp}. If nobody replaced it on purpose, someone may be impersonating this computer."
            ),
        )),
    }
}

/// Modulus size of a DER RSAPublicKey (SEQUENCE { INTEGER n, INTEGER e }).
fn rsa_bits(der: &[u8]) -> Option<usize> {
    fn len_at(d: &[u8], i: usize) -> Option<(usize, usize)> {
        let b = *d.get(i)?;
        if b < 0x80 {
            return Some((b as usize, i + 1));
        }
        let n = (b & 0x7F) as usize;
        let mut v = 0usize;
        for k in 0..n {
            v = (v << 8) | *d.get(i + 1 + k)? as usize;
        }
        Some((v, i + 1 + n))
    }
    if *der.first()? != 0x30 {
        return None;
    }
    let (_, i) = len_at(der, 1)?;
    if *der.get(i)? != 0x02 {
        return None;
    }
    let (n, start) = len_at(der, i + 1)?;
    let body = der.get(start..start + n)?;
    let lead = body.iter().take_while(|b| **b == 0).count();
    let rest = &body[lead..];
    let first = *rest.first()?;
    Some((rest.len() - 1) * 8 + (8 - first.leading_zeros() as usize))
}

/// Run every check against `target` (`host[:port]`).
pub fn run(target: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    let (host, port) = match target.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h.to_string(), p.parse().unwrap_or(3389)),
        _ => (target.trim_matches(['[', ']']).to_string(), 3389),
    };
    let Some(addr) = (host.as_str(), port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
    else {
        out.push(f(
            Level::Bad,
            "Address not found",
            format!("{host} does not resolve"),
        ));
        return out;
    };
    let t = Instant::now();
    match connect(&addr) {
        Ok(_) => out.push(f(
            Level::Ok,
            "Reachable",
            format!("{addr} answered in {} ms", t.elapsed().as_millis()),
        )),
        Err(e) => {
            out.push(f(Level::Bad, "Not reachable", format!("{addr}: {e}")));
            return out;
        }
    }

    // 1. What the server picks when offered everything.
    let all = PROTO_SSL | PROTO_HYBRID | PROTO_HYBRID_EX;
    let (stream, neg) = match negotiate(&addr, all) {
        Ok(x) => x,
        Err(e) => {
            out.push(f(Level::Bad, "Not an RDP server", e));
            return out;
        }
    };
    match neg {
        Neg::Selected(p) if p & (PROTO_HYBRID | PROTO_HYBRID_EX) != 0 => out.push(f(
            Level::Ok,
            "Network Level Authentication",
            "The server uses NLA (CredSSP): you prove who you are before seeing a login screen.",
        )),
        Neg::Selected(PROTO_SSL) => out.push(f(
            Level::Warn,
            "No Network Level Authentication",
            "The server picked TLS without NLA: anyone can reach its login screen. Turn on \
             'Require NLA' on the server (System Properties > Remote).",
        )),
        Neg::Selected(_) | Neg::NoNegotiation => out.push(f(
            Level::Bad,
            "Legacy RDP security only",
            "The server does not use TLS. Its encryption is weak and the server is not authenticated.",
        )),
        Neg::Failure(code) => out.push(f(
            Level::Bad,
            "Negotiation refused",
            format!("the server refused every offered protocol (code {code})"),
        )),
    }

    // 2. TLS details (on the same connection, if TLS or NLA was picked).
    if let Neg::Selected(p) = neg {
        if p != PROTO_RDP {
            match tls_probe(stream, &host) {
                Ok((version, cert)) => {
                    out.push(f(
                        if version == "older TLS" {
                            Level::Bad
                        } else {
                            Level::Ok
                        },
                        "Encryption",
                        version,
                    ));
                    cert_findings(&cert, &host, port, &mut out);
                }
                Err(e) => out.push(f(Level::Warn, "TLS", e)),
            }
        }
    }

    // 3. Does the server insist on NLA, and does it still accept legacy RDP security?
    match negotiate(&addr, PROTO_SSL) {
        Ok((_, Neg::Failure(5))) => out.push(f(
            Level::Ok,
            "NLA required by the server",
            "Clients without NLA are refused.",
        )),
        Ok((_, Neg::Selected(_))) => out.push(f(
            Level::Warn,
            "NLA not required",
            "The server also accepts clients without NLA. NexDesk's 'Require NLA' option protects \
             your own connections.",
        )),
        _ => {}
    }
    match negotiate(&addr, PROTO_RDP) {
        Ok((_, Neg::Selected(PROTO_RDP))) | Ok((_, Neg::NoNegotiation)) => out.push(f(
            Level::Warn,
            "Legacy RDP security accepted",
            "Old clients can still connect without TLS. Set the server's security layer to SSL/TLS.",
        )),
        Ok((_, Neg::Failure(_))) => out.push(f(
            Level::Ok,
            "Legacy RDP security refused",
            "Only TLS-protected connections are accepted.",
        )),
        _ => {}
    }
    out
}

/// `--check`: print the findings for the manager.
pub fn print(target: &str) {
    for x in run(target) {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        println!(
            "{}\t{}\t{}",
            x.level.tag(),
            clean(&x.title),
            clean(&x.detail)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_request_and_reads_confirms() {
        let r = connection_request(0x0B);
        assert_eq!(r.len(), 19);
        assert_eq!(&r[..4], &[3, 0, 0, 19]);
        assert_eq!(&r[15..], &[0x0B, 0, 0, 0]);
        // server picked HYBRID
        let ok = [
            3, 0, 0, 19, 14, 0xD0, 0, 0, 0x12, 0x34, 0, 2, 0x1F, 8, 0, 2, 0, 0, 0,
        ];
        assert_eq!(parse_confirm(&ok).unwrap(), Neg::Selected(2));
        // failure: HYBRID_REQUIRED_BY_SERVER
        let fail = [
            3, 0, 0, 19, 14, 0xD0, 0, 0, 0x12, 0x34, 0, 3, 0, 8, 0, 5, 0, 0, 0,
        ];
        assert_eq!(parse_confirm(&fail).unwrap(), Neg::Failure(5));
        // old server: no negotiation data
        let old = [3, 0, 0, 11, 6, 0xD0, 0, 0, 0x12, 0x34, 0];
        assert_eq!(parse_confirm(&old).unwrap(), Neg::NoNegotiation);
        assert!(parse_confirm(b"HTTP/1.1 400 ").is_err());
    }

    #[test]
    fn rsa_modulus_size() {
        // SEQUENCE { INTEGER (0x00 + 256 bytes, top bit set), INTEGER 65537 }
        let mut n = vec![0x00, 0x80];
        n.extend(std::iter::repeat_n(0x11, 255));
        let mut der = vec![0x30, 0x82, 0x01, 0x0A, 0x02, 0x82, 0x01, 0x01];
        der.extend(&n);
        der.extend([0x02, 0x03, 0x01, 0x00, 0x01]);
        assert_eq!(rsa_bits(&der), Some(2048));
    }
}
