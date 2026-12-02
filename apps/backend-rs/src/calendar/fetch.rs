//! Busca de feeds .ics remotos.
//!
//! A URL vem do usuário e a requisição sai de DENTRO da rede Docker, onde moram o
//! LoginHub, o Postgres e os outros apps. Por isso todo host é resolvido antes e
//! recusado se apontar para endereço privado/loopback, cada redirect é
//! revalidado, e a conexão é fixada no IP já validado (sem janela para DNS
//! rebinding entre a checagem e o connect).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use futures_util::StreamExt;
use url::Url;

use crate::config::Config;

const MAX_REDIRECTS: usize = 3;
const TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug)]
pub struct FeedError(pub String);

impl std::fmt::Display for FeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FeedError {}

fn err<T>(msg: impl Into<String>) -> Result<T, FeedError> {
    Err(FeedError(msg.into()))
}

pub fn is_private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 10
        || a == 127
        || a == 0
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 169 && b == 254) // link-local / metadata de nuvem
        || (a == 100 && (64..=127).contains(&b)) // CGNAT
        || a >= 224 // multicast e reservados
}

pub fn is_private_v6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_private_v4(v4);
    }
    let first = ip.segments()[0];
    (first & 0xffc0) == 0xfe80 || (first & 0xfe00) == 0xfc00
}

pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => is_private_v6(v6),
    }
}

/// webcal:// é só http(s) com outro nome — todo mundo serve por https.
fn normalize_url(raw: &str) -> Result<Url, FeedError> {
    let swapped = if raw.len() >= 9 && raw[..9].eq_ignore_ascii_case("webcal://") {
        format!("https://{}", &raw[9..])
    } else {
        raw.to_string()
    };
    let url = Url::parse(&swapped).or_else(|_| err("URL inválida."))?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return err("Só aceito URLs http(s) ou webcal.");
    }
    Ok(url)
}

/// Resolve o host e devolve um endereço público (ou qualquer um, se liberado).
async fn pick_address(cfg: &Config, url: &Url) -> Result<Option<(String, SocketAddr)>, FeedError> {
    let host = url.host_str().ok_or_else(|| FeedError("URL sem host.".into()))?.to_string();
    let port = url.port_or_known_default().unwrap_or(443);

    // Host já em forma de IP: não há DNS a resolver, só a checagem.
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if !cfg.calendar_allow_private_hosts && is_private(ip) {
            return err(format!("O endereço de \"{host}\" é interno ({ip}) e foi recusado por segurança."));
        }
        return Ok(None);
    }

    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| FeedError(format!("Não consegui resolver o host \"{host}\".")))?
        .collect();
    if addrs.is_empty() {
        return err(format!("Não consegui resolver o host \"{host}\"."));
    }
    if !cfg.calendar_allow_private_hosts {
        if let Some(bad) = addrs.iter().find(|a| is_private(a.ip())) {
            return err(format!("O endereço de \"{host}\" é interno ({}) e foi recusado por segurança.", bad.ip()));
        }
    }
    Ok(Some((host, addrs[0])))
}

/// Baixa o feed e devolve o texto do .ics (com teto de tamanho).
pub async fn fetch_ics_feed(cfg: &Config, raw_url: &str) -> Result<String, FeedError> {
    let mut url = normalize_url(raw_url)?;

    for _hop in 0..=MAX_REDIRECTS {
        let pinned = pick_address(cfg, &url).await?;

        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .user_agent("TodoAPP-CalendarSync/1.0");
        if let Some((host, addr)) = &pinned {
            builder = builder.resolve(host, *addr);
        }
        let client = builder.build().map_err(|e| FeedError(format!("Falha ao preparar o download ({e}).")))?;

        let res = client
            .get(url.clone())
            .header("Accept", "text/calendar, text/plain;q=0.9, */*;q=0.5")
            .send()
            .await
            .map_err(|e| {
                let reason = if e.is_timeout() { "tempo esgotado".to_string() } else { e.to_string() };
                FeedError(format!("Falha ao baixar o feed ({reason})."))
            })?;

        let status = res.status();
        if status.is_redirection() {
            let Some(location) = res.headers().get("location").and_then(|v| v.to_str().ok()) else {
                return err(format!("Redirect {} sem destino.", status.as_u16()));
            };
            url = url.join(location).or_else(|_| err("Redirect inválido."))?; // revalidado no próximo laço
            continue;
        }
        if !status.is_success() {
            return err(format!(
                "O servidor respondeu {} {}.",
                status.as_u16(),
                status.canonical_reason().unwrap_or("")
            ));
        }

        let max = cfg.calendar_max_bytes;
        if res.content_length().is_some_and(|n| n as usize > max) {
            return err(format!("Feed grande demais ({} KB).", res.content_length().unwrap_or(0) / 1024));
        }

        // Lê o corpo abortando se passar do teto — não confia no content-length.
        let mut stream = res.bytes_stream();
        let mut body: Vec<u8> = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| FeedError(format!("Falha ao baixar o feed ({e}).")))?;
            if body.len() + chunk.len() > max {
                return err(format!("Feed passou de {} MB.", max / 1024 / 1024));
            }
            body.extend_from_slice(&chunk);
        }
        let text = String::from_utf8_lossy(&body).into_owned();
        if !text.to_ascii_uppercase().contains("BEGIN:VCALENDAR") {
            return err("A resposta não parece um arquivo .ics (não achei BEGIN:VCALENDAR).");
        }
        return Ok(text);
    }

    err("Redirects demais.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_ranges() {
        for ip in ["10.0.0.1", "127.0.0.1", "172.16.5.4", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "224.0.0.1"] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "1.1.1.1", "172.32.0.1", "100.63.0.1"] {
            assert!(!is_private(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["::1", "::", "fe80::1", "fd00::1", "fc00::1", "::ffff:127.0.0.1", "::ffff:10.1.2.3"] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        assert!(!is_private("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn webcal_becomes_https_and_other_schemes_are_refused() {
        assert_eq!(normalize_url("webcal://exemplo.com/a.ics").unwrap().as_str(), "https://exemplo.com/a.ics");
        assert!(normalize_url("file:///etc/passwd").is_err());
        assert!(normalize_url("ftp://x/y.ics").is_err());
        assert!(normalize_url("não é url").is_err());
    }
}
