//! SSL certificates: who issued them, how long they last, and what is wrong with them, in words people understand.

use crate::util::fmt_date;
use parking_lot::Mutex;
use serde::Serialize;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::client::{Resumption, WebPkiServerVerifier};
use tokio_rustls::rustls::crypto::CryptoProvider;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{self, AlertDescription, CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use x509_parser::prelude::{FromDer, GeneralName, X509Certificate, X509Name};

/// A certificate as a server showed it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cert {
    pub host: String,
    pub expires_at: i64,
    pub issuer: String,
    /// The names it is valid for.
    pub names: Vec<String>,
}

/// The one that needs to be renewed first.
pub fn soonest(certs: &[Cert]) -> Option<&Cert> {
    certs.iter().min_by_key(|c| c.expires_at)
}

/// What the servers showed during one check.
#[derive(Debug, Default)]
pub struct Seen {
    pub certs: Vec<Cert>,
    pub problem: Option<String>,
}

/// Checks certificates like a browser does, and remembers each one, also those of redirects on the way.
#[derive(Debug)]
pub struct Watcher {
    trust: Arc<WebPkiServerVerifier>,
    accept_any: bool,
    seen: Mutex<Seen>,
}

/// The one that the rest of nadi uses too. rustls prefers aws-lc now, but that needs a C compiler and a bigger program.
#[allow(deprecated)]
static CRYPTO: LazyLock<Arc<CryptoProvider>> = LazyLock::new(|| Arc::new(rustls::crypto::ring::default_provider()));

/// The issuers that browsers trust. Shared, because every monitor needs them.
static TRUST: LazyLock<Option<Arc<WebPkiServerVerifier>>> =
    LazyLock::new(|| trust(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() }));

fn trust(roots: RootCertStore) -> Option<Arc<WebPkiServerVerifier>> {
    WebPkiServerVerifier::builder_with_provider(roots.into(), CRYPTO.clone()).build().ok()
}

impl Watcher {
    fn new(trust: Arc<WebPkiServerVerifier>, accept_any: bool) -> Self {
        Watcher { trust, accept_any, seen: Mutex::default() }
    }

    /// When the certificate seen last ends.
    pub fn expiry(&self) -> Option<i64> {
        self.seen.lock().certs.last().map(|c| c.expires_at)
    }

    pub fn take(&self) -> Seen {
        std::mem::take(&mut self.seen.lock())
    }
}

impl ServerCertVerifier for Watcher {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let host = name.to_str();
        if let Some(c) = read(cert, &host) {
            let mut seen = self.seen.lock();
            if !seen.certs.contains(&c) {
                seen.certs.push(c);
            }
        }
        if self.accept_any {
            return Ok(ServerCertVerified::assertion());
        }
        self.trust.verify_server_cert(cert, chain, name, ocsp, now).inspect_err(|e| {
            self.seen.lock().problem = Some(explain(e, cert, chain.is_empty(), &host));
        })
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        if self.accept_any {
            return Ok(HandshakeSignatureValid::assertion());
        }
        self.trust.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        if self.accept_any {
            return Ok(HandshakeSignatureValid::assertion());
        }
        self.trust.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.trust.supported_verify_schemes()
    }
}

fn read(der: &[u8], host: &str) -> Option<Cert> {
    let (_, c) = X509Certificate::from_der(der).ok()?;
    let mut names: Vec<String> = c
        .subject_alternative_name()
        .ok()
        .flatten()
        .into_iter()
        .flat_map(|s| &s.value.general_names)
        .filter_map(|n| match n {
            GeneralName::DNSName(d) => Some(d.to_string()),
            GeneralName::IPAddress(b) => match b.len() {
                4 => <[u8; 4]>::try_from(*b).ok().map(|b| std::net::IpAddr::from(b).to_string()),
                _ => <[u8; 16]>::try_from(*b).ok().map(|b| std::net::IpAddr::from(b).to_string()),
            },
            _ => None,
        })
        .take(100)
        .collect();
    if names.is_empty() {
        names.extend(c.subject().iter_common_name().next().and_then(|n| n.as_str().ok()).map(String::from));
    }
    Some(Cert { host: host.to_string(), expires_at: c.validity().not_after.timestamp() * 1000, issuer: name_of(c.issuer()), names })
}

/// "Let's Encrypt" says more than "R11".
fn name_of(n: &X509Name) -> String {
    let first = n.iter_organization().chain(n.iter_common_name()).find_map(|a| a.as_str().ok().filter(|s| !s.trim().is_empty()));
    first.unwrap_or("an unnamed issuer").to_string()
}

fn explain(e: &rustls::Error, der: &[u8], alone: bool, host: &str) -> String {
    let what = format!("The SSL certificate of {host}");
    let parsed = X509Certificate::from_der(der).ok().map(|(_, c)| c);
    let date = |t: &UnixTime| fmt_date(t.as_secs() as i64 * 1000);
    let rustls::Error::InvalidCertificate(problem) = e else { return format!("{what} can't be used: {e}") };
    match problem {
        CertificateError::ExpiredContext { not_after, .. } => format!("{what} expired on {}", date(not_after)),
        CertificateError::Expired => format!("{what} has expired"),
        CertificateError::NotValidYetContext { not_before, .. } => format!("{what} is only valid from {}", date(not_before)),
        CertificateError::NotValidYet => format!("{what} is not valid yet"),
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            let mut names = read(der, host).map(|c| c.names).unwrap_or_default();
            let more = names.len() > 3;
            names.truncate(3);
            match names.is_empty() {
                true => format!("{what} doesn't name any address"),
                false => format!("{what} is for other addresses: {}{}", names.join(", "), if more { " and more" } else { "" }),
            }
        }
        CertificateError::Revoked => format!("{what} was revoked by its issuer"),
        _ if parsed.as_ref().is_some_and(|c| c.subject() == c.issuer()) => format!("{what} is self-signed, so browsers don't trust it"),
        CertificateError::UnknownIssuer => {
            let issuer = parsed.map(|c| name_of(c.issuer())).unwrap_or_default();
            // By far the most common reason, and invisible in browsers that know the missing one already.
            let hint = if alone { ". The server may have to send the intermediate certificate too" } else { "" };
            format!("{what} can't be traced to an issuer that browsers trust. It was issued by {issuer}{hint}")
        }
        other => format!("{what} is not valid: {other}"),
    }
}

/// What to say when a connection fails before there is a certificate to look at.
pub fn describe(e: &(dyn std::error::Error + 'static)) -> Option<String> {
    let mut cur = Some(e);
    while let Some(mut e) = cur {
        // An I/O error doesn't list the error inside it as its source, and there can be several around each other.
        while let Some(inner) = e.downcast_ref::<std::io::Error>().and_then(|e| e.get_ref()) {
            e = inner;
        }
        match e.downcast_ref::<rustls::Error>() {
            Some(rustls::Error::InvalidMessage(_)) => return Some("The server doesn't answer with SSL on this port".into()),
            Some(rustls::Error::AlertReceived(AlertDescription::ProtocolVersion) | rustls::Error::PeerIncompatible(_)) => {
                return Some("The server only offers SSL versions that are no longer safe (older than TLS 1.2)".into())
            }
            Some(rustls::Error::AlertReceived(AlertDescription::HandshakeFailure)) => {
                return Some("The server refused the SSL connection. It may only offer old versions, or have no certificate for this name".into())
            }
            Some(rustls::Error::AlertReceived(AlertDescription::UnrecognisedName)) => return Some("The server has no SSL certificate for this name".into()),
            _ => cur = e.source(),
        }
    }
    None
}

/// The settings for connections of one monitor, and what is seen on them.
pub fn config(accept_any: bool) -> Option<(ClientConfig, Arc<Watcher>)> {
    let watcher = Arc::new(Watcher::new(TRUST.clone()?, accept_any));
    let mut config = ClientConfig::builder_with_provider(CRYPTO.clone())
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(watcher.clone())
        .with_no_client_auth();
    // A resumed session doesn't show the certificate again.
    config.resumption = Resumption::disabled();
    Some((config, watcher))
}

/// The host and port of an SSL monitor: `example.com`, `mail.example.com:465`, `[::1]:8443`.
pub fn address(target: &str) -> Option<(String, u16)> {
    let (host, port) = match target.strip_prefix('[').and_then(|t| t.split_once(']')) {
        Some((h, "")) => (h, None),
        Some((h, rest)) => (h, Some(rest.strip_prefix(':')?)),
        None if target.parse::<std::net::Ipv6Addr>().is_ok() => (target, None),
        None => target.split_once(':').map_or((target, None), |(h, p)| (h, Some(p))),
    };
    let port = port.map_or(Some(443), |p| p.parse().ok().filter(|p| *p > 0))?;
    ServerName::try_from(host).ok()?;
    Some((host.to_string(), port))
}

/// How a server switches from plain text to SSL. Most ports start with SSL right away.
fn upgrade_for(chosen: Option<&str>, port: u16) -> &str {
    match chosen.unwrap_or("auto") {
        "auto" => match port {
            25 | 587 | 2525 => "smtp",
            143 => "imap",
            110 => "pop3",
            5432 => "postgres",
            _ => "none",
        },
        other => other,
    }
}
pub const UPGRADES: &[&str] = &["auto", "none", "smtp", "imap", "pop3", "postgres"];

/// Connects and returns how long it took until the connection was secure.
pub async fn connect(config: &Arc<ClientConfig>, target: &str, upgrade: Option<&str>, timeout: Duration) -> Result<Duration, String> {
    let (host, port) = address(target).ok_or("Enter a host, or host:port")?;
    let name = ServerName::try_from(host.clone()).map_err(|_| "Enter a host, or host:port")?;
    let started = Instant::now();
    let work = async {
        let mut tcp = TcpStream::connect((host.as_str(), port)).await.map_err(|e| format!("Connection failed: {e}"))?;
        switch(&mut tcp, upgrade_for(upgrade, port)).await?;
        let mut tls = tokio_rustls::TlsConnector::from(config.clone())
            .connect(name, tcp)
            .await
            .map_err(|e| describe(&e).unwrap_or_else(|| format!("Connection failed: {e}")))?;
        let took = started.elapsed();
        let _ = tokio::time::timeout(Duration::from_secs(1), tls.shutdown()).await;
        Ok(took)
    };
    tokio::time::timeout(timeout, work).await.unwrap_or_else(|_| Err(format!("Timed out after {}s", timeout.as_secs())))
}

async fn switch(s: &mut TcpStream, upgrade: &str) -> Result<(), String> {
    let refused = |got: &str| format!("The server didn't switch to SSL: {}", super::checks::truncate(got.trim(), 120));
    match upgrade {
        "smtp" => {
            for (say, want) in [("", "220"), ("EHLO nadi\r\n", "250"), ("STARTTLS\r\n", "220")] {
                s.write_all(say.as_bytes()).await.map_err(|e| format!("Connection failed: {e}"))?;
                // "250-SIZE" is followed by more lines, "250 SIZE" is the last one.
                let l = answer(s, |l| l.as_bytes().get(3) != Some(&b'-')).await?;
                if !l.starts_with(want) {
                    return Err(refused(&l));
                }
            }
        }
        "imap" => {
            answer(s, |_| true).await?;
            s.write_all(b"n1 STARTTLS\r\n").await.map_err(|e| format!("Connection failed: {e}"))?;
            let l = answer(s, |l| !l.starts_with("* ")).await?;
            if !l.starts_with("n1 OK") {
                return Err(refused(&l));
            }
        }
        "pop3" => {
            answer(s, |_| true).await?;
            s.write_all(b"STLS\r\n").await.map_err(|e| format!("Connection failed: {e}"))?;
            let l = answer(s, |_| true).await?;
            if !l.starts_with("+OK") {
                return Err(refused(&l));
            }
        }
        "postgres" => {
            s.write_all(&[0, 0, 0, 8, 4, 210, 22, 47]).await.map_err(|e| format!("Connection failed: {e}"))?;
            if s.read_u8().await.map_err(|e| format!("Connection failed: {e}"))? != b'S' {
                return Err("This PostgreSQL server has SSL turned off".into());
            }
        }
        _ => {}
    }
    Ok(())
}

/// Reads lines up to the last one of an answer. One byte at a time, because what follows belongs to SSL.
async fn answer(s: &mut TcpStream, last: impl Fn(&str) -> bool) -> Result<String, String> {
    for _ in 0..100 {
        let mut line = Vec::new();
        while line.last() != Some(&b'\n') {
            if line.len() > 2000 {
                return Err("The server sent something unexpected before SSL started".into());
            }
            line.push(s.read_u8().await.map_err(|_| "The server closed the connection before SSL started")?);
        }
        let line = String::from_utf8_lossy(&line).into_owned();
        if last(&line) {
            return Ok(line);
        }
    }
    Err("The server sent something unexpected before SSL started".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made for these tests, valid from 2026 to 2036. The keys were thrown away.
    const CA: &[u8] = include_bytes!("../../tests/certs/ca.der");
    const SITE: &[u8] = include_bytes!("../../tests/certs/site.der");
    const OWN: &[u8] = include_bytes!("../../tests/certs/self-signed.der");
    const IN_2030: u64 = 1_900_000_000;

    fn look(cert: &[u8], host: &str, at: u64, trusted: bool, accept_any: bool) -> (bool, Seen) {
        let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        if trusted {
            roots.add(CertificateDer::from(CA)).unwrap();
        }
        let w = Watcher::new(super::trust(roots).unwrap(), accept_any);
        let name = ServerName::try_from(host).unwrap();
        let ok = w.verify_server_cert(&CertificateDer::from(cert), &[], &name, &[], UnixTime::since_unix_epoch(Duration::from_secs(at))).is_ok();
        (ok, w.take())
    }

    #[test]
    fn says_what_is_wrong_with_a_certificate() {
        let (ok, seen) = look(SITE, "www.example.test", IN_2030, true, false);
        assert!(ok && seen.problem.is_none());
        let c = &seen.certs[0];
        assert_eq!((c.host.as_str(), c.issuer.as_str(), c.names.join(" ")), ("www.example.test", "nadi test issuer", "example.test www.example.test".into()));

        let problem = |cert, host, at, trusted| {
            let (ok, seen) = look(cert, host, at, trusted, false);
            assert!(!ok && seen.certs.len() == 1, "a bad certificate is still shown");
            seen.problem.unwrap()
        };
        assert!(problem(SITE, "example.test", 4_000_000_000, true).starts_with("The SSL certificate of example.test expired on "));
        assert!(problem(SITE, "example.test", 1_000_000_000, true).contains("is only valid from "));
        assert_eq!(problem(SITE, "shop.test", IN_2030, true), "The SSL certificate of shop.test is for other addresses: example.test, www.example.test");
        assert!(problem(SITE, "example.test", IN_2030, false).contains("browsers trust. It was issued by nadi test issuer. The server may have to send"));
        assert_eq!(problem(OWN, "own.test", IN_2030, false), "The SSL certificate of own.test is self-signed, so browsers don't trust it");

        let (ok, seen) = look(OWN, "own.test", IN_2030, false, true);
        assert!(ok && seen.problem.is_none() && seen.certs.len() == 1, "accepted, but still watched");
    }

    #[test]
    fn addresses() {
        let a = |t| address(t).map(|(h, p)| format!("{h} {p}"));
        assert_eq!(a("example.com").as_deref(), Some("example.com 443"));
        assert_eq!(a("mail.example.com:465").as_deref(), Some("mail.example.com 465"));
        assert_eq!((a("[::1]:8443").as_deref(), a("::1").as_deref()), (Some("::1 8443"), Some("::1 443")));
        assert!([a(""), a("a b"), a("example.com:"), a("example.com:0"), a("example.com:99999"), a("https://example.com")].iter().all(Option::is_none));
        assert_eq!((upgrade_for(None, 587), upgrade_for(Some("auto"), 443), upgrade_for(Some("imap"), 9143)), ("smtp", "none", "imap"));
    }
}
