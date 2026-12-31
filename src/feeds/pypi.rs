//! PyPI's changelog over XML-RPC: every change since a serial number.

use std::collections::HashSet;

use async_trait::async_trait;
use laravel::http::client;
use laravel::stream::TryStreamExt;

use super::{Feed, Limits, Pulled, Release, fetch, pulled};
use crate::catalogue::packages;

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
    let request = client::post(API).body(call, "text/xml");
    fetch("PyPI", request, &[], limits, async |response| {
        let mut body = Vec::new();
        let mut chunks = response.chunks();
        while body.len() <= max_bytes
            && let Some(chunk) = chunks.try_next().await?
        {
            body.extend_from_slice(&chunk);
        }
        let over_cap = body.len() > max_bytes;
        body.truncate(max_bytes);
        // Lossy only where the cap split a character: a valid body is not copied.
        let body = String::from_utf8(body).unwrap_or_else(|cut| String::from_utf8_lossy(cut.as_bytes()).into_owned());
        if body.contains("<fault>") || !(over_cap || body.contains("</methodResponse>")) {
            return Err(laravel::Error::msg(format!("PyPI did not answer {method}")));
        }
        Ok((body, over_cap))
    })
    .await
}

struct Row<'a> {
    name: &'a str,
    /// Absent from a change to the project itself.
    version: Option<&'a str>,
    serial: u64,
}

/// The whole rows of a changelog answer: name, version, timestamp, action and serial each.
// ponytail: a scanner for the one shape Python's xmlrpc writes, strings left escaped (names need
// none). Rows of another shape are skipped, and a body of nothing else is an error; take an XML-RPC
// parser if PyPI changes it.
fn rows(body: &str) -> laravel::Result<Vec<Row<'_>>> {
    let Some((whole, _)) = body.rsplit_once(ROW_END) else {
        return Ok(Vec::new());
    };
    let mut unknown = 0;
    let rows: Vec<Row<'_>> = whole
        .split(ROW_END)
        .filter_map(|segment| segment.rsplit_once(ROW_START))
        .filter(|(_, fields)| !fields.trim().is_empty())
        .filter_map(|(_, fields)| {
            let row = row(fields);
            unknown += u64::from(row.is_none());
            row
        })
        .collect();
    if unknown > 0 {
        let error = laravel::Error::msg(format!("PyPI's changelog has {unknown} rows of an unknown shape"));
        if rows.is_empty() {
            return Err(error);
        }
        laravel::report(error);
    }
    Ok(rows)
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
