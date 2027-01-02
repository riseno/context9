//! Outgoing HTTP for ingestion. Every host must be public, every redirect hop is checked again,
//! and bodies are read in chunks up to a byte cap.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use laravel::http::client::{self, StreamedResponse, reqwest, reqwest::Url};
use laravel::stream::TryStreamExt;
use laravel::{task, workflow};

use crate::config::ingest::Ingest;

pub(crate) const USER_AGENT: &str = "context9bot/0.1";

/// What asking again cannot change: a URL [`check_url`] refuses, a 4xx status but 408 and 429, a
/// redirect loop, an answer over its byte cap. Anything else, such as a DNS lookup, a connection,
/// a timeout or a 5xx status that failed, may answer next time.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Refused(String);

pub(crate) fn refused(message: impl Into<String>) -> laravel::Error {
    Refused(message.into()).into()
}

/// `error` as a step's final failure when it is [`Refused`], else as one the step tries again.
pub fn fatal_if_refused(error: laravel::Error) -> laravel::Error {
    match error.is::<Refused>() {
        true => workflow::fatal(error),
        false => error,
    }
}

#[derive(Debug, Clone)]
pub struct Page {
    /// The URL that answered, after redirects.
    pub url: Url,
    pub content_type: Option<String>,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

/// https only (http too when `INGEST_ALLOW_LOCAL`), no credentials in the URL, host resolved and
/// every address public. Returns the parsed URL and the addresses it resolved to (none when
/// local hosts are allowed, which skips the lookup).
pub async fn check_url(url: &str) -> laravel::Result<(Url, Vec<SocketAddr>)> {
    let config = Ingest::current();
    let parsed = Url::parse(url).map_err(|error| refused(format!("invalid URL: {error}")))?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(refused("only https:// URLs are allowed"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(refused("URLs must not contain credentials"));
    }
    if config.allow_local {
        return Ok((parsed, Vec::new()));
    }
    let host = parsed.host_str().unwrap_or_default();
    let port = parsed.port_or_known_default().unwrap_or(443);
    let addresses: Vec<SocketAddr> = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => tokio::net::lookup_host((host, port)).await?.collect(),
    };
    if addresses.is_empty() || addresses.iter().any(|address| is_private(address.ip())) {
        return Err(refused(format!("host `{host}` is a private or local address")));
    }
    // Checked after the address so a redirect to `http://169.254.169.254/` reads as what it is.
    if parsed.scheme() != "https" {
        return Err(refused("only https:// URLs are allowed"));
    }
    Ok((parsed, addresses))
}

/// GET with manual redirects (at most `INGEST_MAX_REDIRECTS`), [`check_url`] on every hop, the
/// checked addresses pinned for the connection, `INGEST_HTTP_TIMEOUT_SECONDS` per hop, and the
/// body aborted past `max_bytes`. A status of 400 or more is an error.
pub async fn fetch(url: &str, max_bytes: u64) -> laravel::Result<Page> {
    match get(url, max_bytes).await? {
        Ok(page) => Ok(page),
        Err(status) => Err(status_error(status)),
    }
}

/// `Ok(None)` for 404 and 410, [`fetch`] otherwise.
pub async fn fetch_optional(url: &str, max_bytes: u64) -> laravel::Result<Option<Page>> {
    match get(url, max_bytes).await? {
        Ok(page) => Ok(Some(page)),
        Err(404 | 410) => Ok(None),
        Err(status) => Err(status_error(status)),
    }
}

pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_private_v4(ip),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => is_private_v4(ip),
            None => is_private_v6(ip),
        },
    }
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
}

fn is_private_v6(ip: Ipv6Addr) -> bool {
    // NAT64 (`64:ff9b::/96`), IPv4-compatible (`::/96`) and 6to4 (`2002::/16`) addresses reach the
    // IPv4 address they hold.
    let octets = ip.octets();
    let embedded = match ip.segments() {
        [0x64, 0xff9b, 0, 0, 0, 0, _, _] | [0, 0, 0, 0, 0, 0, _, _] => Some([12, 13, 14, 15]),
        [0x2002, ..] => Some([2, 3, 4, 5]),
        _ => None,
    };
    if let Some(indexes) = embedded {
        return is_private_v4(Ipv4Addr::from(indexes.map(|index| octets[index])));
    }
    let site_local = ip.segments()[0] & 0xffc0 == 0xfec0;
    // Local-use NAT64 (RFC 8215, `64:ff9b:1::/48`) maps to whatever the operator chose, private space included.
    let local_nat64 = ip.segments()[..3] == [0x64, 0xff9b, 1];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
        || ip.is_multicast()
        || site_local
        || local_nat64
}

/// The page, or the status of a 4xx/5xx answer, with [`fetch`]'s checks.
pub async fn get(url: &str, max_bytes: u64) -> laravel::Result<Result<Page, u16>> {
    let config = Ingest::current();
    let timeout = Duration::from_secs(config.http_timeout_seconds);
    let mut next = url.to_owned();
    for _ in 0..=config.max_redirects {
        let (url, addresses) = check_url(&next).await?;
        let hop = task::timeout(timeout, hop(url, addresses, max_bytes))
            .await
            .map_err(|_| laravel::Error::msg(format!("request timed out after {} seconds", timeout.as_secs())))??;
        match hop {
            Hop::Redirect(location) => next = location.into(),
            Hop::Page(page) => return Ok(Ok(page)),
            Hop::Failed(status) => return Ok(Err(status)),
        }
    }
    Err(refused("too many redirects"))
}

enum Hop {
    Redirect(Url),
    Page(Page),
    Failed(u16),
}

async fn hop(url: Url, addresses: Vec<SocketAddr>, max_bytes: u64) -> laravel::Result<Hop> {
    let host = url.host_str().unwrap_or_default().to_owned();
    let response = client::get(url.as_str())
        .user_agent(USER_AGENT)
        .configure_transport(move |transport| {
            // A proxy would resolve the host itself, ignoring the checked addresses.
            let transport = transport.redirect(reqwest::redirect::Policy::none()).no_proxy();
            if addresses.is_empty() {
                transport
            } else {
                transport.resolve_to_addrs(&host, &addresses)
            }
        })
        .stream()
        .await?;

    let status = response.status().as_u16();
    if response.redirect() {
        let location = response
            .header("location")
            .and_then(|location| url.join(location).ok())
            .ok_or_else(|| refused("redirect without a valid location"))?;
        return Ok(Hop::Redirect(location));
    }
    if status >= 400 {
        return Ok(Hop::Failed(status));
    }
    let header = |name: &str| response.header(name).map(str::to_owned);
    let (content_type, etag) = (header("content-type"), header("etag"));
    Ok(Hop::Page(Page {
        url,
        content_type,
        etag,
        body: body_within(response, max_bytes).await?,
    }))
}

/// The response's body, refused past `max_bytes`: from its `Content-Length` before any of it is
/// read, else once what was read passes it.
pub async fn body_within(response: StreamedResponse, max_bytes: u64) -> laravel::Result<Vec<u8>> {
    let declared = response
        .header("content-length")
        .and_then(|length| length.parse::<u64>().ok());
    if declared.is_some_and(|length| length > max_bytes) {
        return Err(too_large(max_bytes));
    }
    let mut body = Vec::new();
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks.try_next().await? {
        if (body.len() + chunk.len()) as u64 > max_bytes {
            return Err(too_large(max_bytes));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn too_large(max_bytes: u64) -> laravel::Error {
    refused(format!("response is larger than {max_bytes} bytes"))
}

fn status_error(status: u16) -> laravel::Error {
    let message = format!("request failed with status {status}");
    match status {
        408 | 429 | 500.. => laravel::Error::msg(message),
        _ => refused(message),
    }
}
