//! PyPI's changelog over XML-RPC: every change since a serial number.

use std::collections::HashSet;
use std::time::Duration;

use async_trait::async_trait;
use laravel::http::client::{self, reqwest};
use laravel::stream::TryStreamExt;
use laravel::task;

use super::{Feed, Limits, Pulled, Release};
use crate::catalogue::packages;
use crate::ingest::net;

const API: &str = "https://pypi.org/pypi";
const ROW_START: &str = "<value><array><data>";
const ROW_END: &str = "</data></array></value>";

pub struct Pypi;

#[async_trait]
impl Feed for Pypi {
    fn name(&self) -> &'static str {
        "pypi"
    }

    async fn pull(&self, cursor: Option<&str>, _etag: Option<&str>, limits: &Limits) -> laravel::Result<Pulled> {
        let Some(cursor) = cursor else {
            let (body, _) = call("changelog_last_serial", None, limits).await?;
            let serial = body
                .split_once("<int>")
                .and_then(|(_, rest)| rest.split_once("</int>"))
                .and_then(|(serial, _)| serial.parse::<u64>().ok())
                .ok_or_else(|| laravel::Error::msg("PyPI named no last serial"))?;
            return Ok(pulled(Vec::new(), serial, true));
        };
        let since: u64 = cursor.parse()?;
        let (body, over_cap) = call("changelog_since_serial", Some(since), limits).await?;
        let rows = rows(&body)?;
        if over_cap && rows.is_empty() {
            return Err(laravel::Error::msg(format!(
                "PyPI's changelog holds no whole row in {} bytes",
                limits.max_bytes
            )));
        }

        // Rows come oldest first, so stopping at one leaves only later serials.
        let mut releases = Vec::new();
        let mut seen = HashSet::new();
        let mut next = since;
        let mut caught_up = !over_cap;
        for row in rows {
            if let Some(version) = row.version {
                let name = packages::pypi_name(row.name);
                if !seen.contains(&(name.clone(), version)) {
                    if releases.len() >= limits.max_events.max(1) {
                        caught_up = false;
                        break;
                    }
                    seen.insert((name.clone(), version));
                    releases.push(Release {
                        registry: "pypi",
                        name,
                        version: version.to_owned(),
                    });
                }
            }
            next = next.max(row.serial);
        }
        Ok(pulled(releases, next, caught_up))
    }
}

fn pulled(releases: Vec<Release>, serial: u64, caught_up: bool) -> Pulled {
    Pulled {
        releases,
        cursor: serial.to_string(),
        etag: None,
        caught_up,
        states: Vec::new(),
    }
}

/// The method's answer, and whether it was cut at `max_bytes`. The changelog has no pages, so
/// refusing a long one would leave the feed on the same serial for ever.
async fn call(method: &str, argument: Option<u64>, limits: &Limits) -> laravel::Result<(String, bool)> {
    let param = argument.map_or_else(String::new, |value| {
        format!("<param><value><int>{value}</int></value></param>")
    });
    let call = format!(
        "<?xml version='1.0'?><methodCall><methodName>{method}</methodName><params>{param}</params></methodCall>"
    );
    let max_bytes = usize::try_from(limits.max_bytes).unwrap_or(usize::MAX);
    let request = async {
        let response = client::post(API)
            .user_agent(net::USER_AGENT)
            .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()))
            .body(call, "text/xml")
            .stream()
            .await?;
        let status = response.status().as_u16();
        if status >= 300 {
            return Err(laravel::Error::msg(format!("PyPI answered status {status}")));
        }
        let mut body = Vec::new();
        let mut chunks = response.chunks();
        while body.len() <= max_bytes
            && let Some(chunk) = chunks.try_next().await?
        {
            body.extend_from_slice(&chunk);
        }
        let over_cap = body.len() > max_bytes;
        body.truncate(max_bytes);
        let body = String::from_utf8_lossy(&body).into_owned();
        if body.contains("<fault>") || !(over_cap || body.contains("</methodResponse>")) {
            return Err(laravel::Error::msg(format!("PyPI did not answer {method}")));
        }
        Ok((body, over_cap))
    };
    task::timeout(Duration::from_secs(limits.max_seconds), request)
        .await
        .map_err(|_| laravel::Error::msg("PyPI did not answer in time"))?
}

struct Row<'a> {
    name: &'a str,
    /// Absent from a change to the project itself.
    version: Option<&'a str>,
    serial: u64,
}

/// The whole rows of a changelog answer: name, version, timestamp, action and serial each.
// ponytail: a scanner for the one shape Python's xmlrpc writes, strings left escaped (names need
// none). Another shape is an error here; take an XML-RPC parser if PyPI changes it.
fn rows(body: &str) -> laravel::Result<Vec<Row<'_>>> {
    let Some((whole, _)) = body.rsplit_once(ROW_END) else {
        return Ok(Vec::new());
    };
    whole
        .split(ROW_END)
        .filter_map(|segment| segment.rsplit_once(ROW_START))
        .filter(|(_, fields)| !fields.trim().is_empty())
        .map(|(_, fields)| {
            row(fields).ok_or_else(|| laravel::Error::msg("PyPI's changelog has a row of an unknown shape"))
        })
        .collect()
}

fn row(fields: &str) -> Option<Row<'_>> {
    let mut values = fields
        .split("<value>")
        .skip(1)
        .map(|value| value.split_once("</value>").map(|(value, _)| value));
    let name = text(values.next()??, "string")?;
    let version = match values.next()?? {
        "<nil/>" => None,
        version => Some(text(version, "string")?).filter(|version| !version.is_empty()),
    };
    let serial = text(values.nth(2)??, "int")?.parse().ok()?;
    Some(Row { name, version, serial })
}

fn text<'a>(value: &'a str, tag: &str) -> Option<&'a str> {
    value
        .strip_prefix('<')?
        .strip_prefix(tag)?
        .strip_prefix('>')?
        .strip_suffix('>')?
        .strip_suffix(tag)?
        .strip_suffix("</")
}
