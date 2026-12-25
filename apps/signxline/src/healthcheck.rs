//! `signxline healthcheck`: asks the server of this configuration for
//! `/readyz`. For the container's health check, as the image has no other
//! program that could ask.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Context, bail};

use crate::config::ServerConfig;

/// Less than the 5 s the image gives the whole check.
const TIMEOUT: Duration = Duration::from_secs(4);

/// `Ok` when the server on this machine answers `/readyz` with 200. It has
/// no certificate check: it sends nothing, asks its own machine only, and
/// the certificate is for the public name.
pub async fn check(server: &ServerConfig) -> anyhow::Result<()> {
    let scheme = if server.tls.is_some() {
        "https"
    } else {
        "http"
    };
    let url = format!("{scheme}://{}/readyz", local(server.listen));
    let http = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .tls_certs_only([])
        .tls_danger_accept_invalid_certs(true)
        .build()?;
    let unreachable = || format!("no answer from {url}");
    let answer = http.get(&url).send().await.with_context(unreachable)?;
    let status = answer.status();
    if status != reqwest::StatusCode::OK {
        let body = answer.text().await.unwrap_or_default();
        bail!("not ready: {url} answered {}: {body}", status.as_u16());
    }
    Ok(())
}

/// Where a server that listens on `listen` can be reached from its own
/// machine: "every address" is not one to connect to.
fn local(listen: SocketAddr) -> SocketAddr {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    SocketAddr::new(ip, listen.port())
}

#[cfg(test)]
mod tests {
    use super::local;

    #[test]
    fn every_address_becomes_loopback() {
        for (listen, expected) in [
            ("0.0.0.0:8443", "127.0.0.1:8443"),
            ("[::]:443", "[::1]:443"),
            ("127.0.0.1:8080", "127.0.0.1:8080"),
            ("10.1.2.3:8443", "10.1.2.3:8443"),
        ] {
            assert_eq!(local(listen.parse().unwrap()).to_string(), expected);
        }
    }
}
