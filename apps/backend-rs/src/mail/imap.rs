//! Cliente IMAP somente leitura (EXAMINE + BODY.PEEK: não marca nada como lido no servidor).
//!
//! O host vem do usuário, então a conexão só vai para endereço público (mesma regra do feed de
//! calendário). TLS é obrigatório; o modo sem TLS existe só para teste local, ligado por variável.

use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_imap::Client;
use chrono::{NaiveDateTime, Utc};
use futures_util::TryStreamExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::calendar::fetch::is_private;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const OP_TIMEOUT: Duration = Duration::from_secs(90);
const FETCH_CHUNK: usize = 25;
/// Só o começo da mensagem: texto e cabeçalhos bastam, anexos grandes ficam de fora.
const PARTIAL_BYTES: u32 = 262_144;

#[derive(Debug, Clone)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// Só teste local: aceita endereço privado e conexão sem TLS.
    pub test_plain: bool,
}

#[derive(Debug)]
pub enum ImapError {
    /// Servidor recusou o login (senha errada, senha de app ausente, IMAP desligado).
    Login(String),
    Network(String),
}

impl std::fmt::Display for ImapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Login(m) => write!(f, "login recusado: {m}"),
            Self::Network(m) => write!(f, "{m}"),
        }
    }
}

#[derive(Debug)]
pub struct RawMail {
    pub uid: u32,
    pub internal_date: Option<NaiveDateTime>,
    pub seen: bool,
    pub raw: Vec<u8>,
}

#[derive(Debug)]
pub struct Batch {
    pub uidvalidity: u32,
    /// Os UIDs antigos deixaram de valer (ou primeira sincronização): descartar o que havia da pasta.
    pub reset: bool,
    pub mails: Vec<RawMail>,
    /// Maior UID existente na pasta agora: o cursor pode ir até aqui se nada ficou para trás.
    pub highest_uid: u32,
}

fn net<E: std::fmt::Display>(e: E) -> ImapError {
    ImapError::Network(e.to_string())
}

fn imap_err(e: async_imap::error::Error) -> ImapError {
    match e {
        async_imap::error::Error::No(m) | async_imap::error::Error::Bad(m) => ImapError::Login(m),
        other => ImapError::Network(other.to_string()),
    }
}

fn tls_config() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("versões TLS")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

async fn resolve(t: &Target) -> Result<SocketAddr, ImapError> {
    let addrs = timeout(CONNECT_TIMEOUT, tokio::net::lookup_host((t.host.as_str(), t.port)))
        .await
        .map_err(|_| net("DNS demorou demais"))?
        .map_err(|e| net(format!("DNS: {e}")))?;
    let mut any = false;
    for a in addrs {
        any = true;
        if t.test_plain || !is_private(a.ip()) {
            return Ok(a);
        }
    }
    Err(net(if any { "endereço do servidor não é público" } else { "servidor não encontrado" }))
}

async fn tcp_connect(t: &Target) -> Result<TcpStream, ImapError> {
    let addr = resolve(t).await?;
    timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| net("conexão demorou demais"))?
        .map_err(|e| net(format!("conexão: {e}")))
}

async fn tls_connect(tcp: TcpStream, t: &Target) -> Result<tokio_rustls::client::TlsStream<TcpStream>, ImapError> {
    let name = rustls::pki_types::ServerName::try_from(t.host.clone()).map_err(|_| net("nome do servidor inválido"))?;
    timeout(CONNECT_TIMEOUT, TlsConnector::from(tls_config()).connect(name, tcp))
        .await
        .map_err(|_| net("TLS demorou demais"))?
        .map_err(|e| net(format!("TLS: {e}")))
}

type Sess<S> = async_imap::Session<S>;

async fn open<S>(stream: S, t: &Target) -> Result<Sess<S>, ImapError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut client = Client::new(stream);
    // Saudação do servidor (`* OK ...`): sem ler, o login espera para sempre.
    match timeout(CONNECT_TIMEOUT, client.read_response()).await {
        Ok(Ok(Some(_))) => {}
        Ok(Ok(None)) => return Err(net("servidor fechou a conexão")),
        Ok(Err(e)) => return Err(net(format!("saudação: {e}"))),
        Err(_) => return Err(net("servidor não respondeu")),
    }
    match timeout(OP_TIMEOUT, client.login(&t.user, &t.password)).await {
        Ok(Ok(s)) => Ok(s),
        Ok(Err((e, _))) => Err(imap_err(e)),
        Err(_) => Err(net("login demorou demais")),
    }
}

/// Confere usuário e senha (usado ao cadastrar a conta).
pub async fn test_login(t: &Target) -> Result<(), ImapError> {
    let tcp = tcp_connect(t).await?;
    if t.test_plain {
        let mut s = open(tcp, t).await?;
        let _ = s.logout().await;
    } else {
        let mut s = open(tls_connect(tcp, t).await?, t).await?;
        let _ = s.logout().await;
    }
    Ok(())
}

/// Traz as mensagens novas da pasta. `cursor` = (uidvalidity, último uid já processado).
pub async fn fetch_new(
    t: &Target,
    folder: &str,
    cursor: Option<(u32, u32)>,
    since_days: i64,
    max: usize,
) -> Result<Batch, ImapError> {
    let tcp = tcp_connect(t).await?;
    if t.test_plain {
        fetch_inner(open(tcp, t).await?, folder, cursor, since_days, max).await
    } else {
        fetch_inner(open(tls_connect(tcp, t).await?, t).await?, folder, cursor, since_days, max).await
    }
}

async fn fetch_inner<S>(
    mut s: Sess<S>,
    folder: &str,
    cursor: Option<(u32, u32)>,
    since_days: i64,
    max: usize,
) -> Result<Batch, ImapError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let result = async {
        let mailbox = timeout(OP_TIMEOUT, s.examine(folder)).await.map_err(|_| net("EXAMINE demorou"))?.map_err(imap_err)?;
        let uidvalidity = mailbox.uid_validity.ok_or_else(|| net("servidor sem UIDVALIDITY"))?;
        let reset = cursor.is_none_or(|(v, _)| v != uidvalidity);

        let query = if reset {
            let since = (Utc::now() - chrono::Duration::days(since_days.max(1))).format("%d-%b-%Y");
            format!("SINCE {since}")
        } else {
            format!("UID {}:*", cursor.map_or(1, |(_, last)| last.saturating_add(1)))
        };
        let found = timeout(OP_TIMEOUT, s.uid_search(&query)).await.map_err(|_| net("SEARCH demorou"))?.map_err(imap_err)?;
        let floor = if reset { 0 } else { cursor.map_or(0, |(_, l)| l) };
        let mut uids: Vec<u32> = found.into_iter().filter(|u| *u > floor).collect();
        uids.sort_unstable();
        let highest_uid = uids.last().copied().unwrap_or(floor);
        // Primeira sincronização: as mais recentes. Depois: as mais antigas primeiro, o resto vem no próximo ciclo.
        if reset && uids.len() > max {
            uids = uids.split_off(uids.len() - max);
        } else {
            uids.truncate(max);
        }

        let mut mails = Vec::with_capacity(uids.len());
        for chunk in uids.chunks(FETCH_CHUNK) {
            let set = chunk.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
            let query = format!("(UID FLAGS INTERNALDATE BODY.PEEK[]<0.{PARTIAL_BYTES}>)");
            let stream = timeout(OP_TIMEOUT, s.uid_fetch(&set, &query)).await.map_err(|_| net("FETCH demorou"))?.map_err(imap_err)?;
            let fetched: Vec<_> = timeout(OP_TIMEOUT, stream.try_collect()).await.map_err(|_| net("FETCH demorou"))?.map_err(imap_err)?;
            for f in fetched {
                let (Some(uid), Some(body)) = (f.uid, f.body()) else { continue };
                mails.push(RawMail {
                    uid,
                    internal_date: f.internal_date().map(|d| d.naive_utc()),
                    seen: f.flags().any(|fl| matches!(fl, async_imap::types::Flag::Seen)),
                    raw: body.to_vec(),
                });
            }
        }
        Ok(Batch { uidvalidity, reset, mails, highest_uid })
    }
    .await;
    let _ = s.logout().await;
    result
}
