use std::net::{IpAddr, Ipv6Addr};

use context9_core::LibraryId;
use laravel::model::{create, model};
use laravel::rate_limit::{self, Limit};
use laravel::time::Timestamp;

use crate::config::feedback::Feedback as Limits;
use crate::ondemand;
use crate::retrieval;

/// An agent's rating of the documentation a library served. Anonymous, and without the query.
#[model(table = "feedback")]
pub struct Feedback {
    pub id: u64,
    pub library_id: u64,
    /// 0 (useless) to 5 (fully answered).
    pub score: i16,
    /// `missing`, `outdated`, `incorrect`, `irrelevant` or `other`.
    pub issue: Option<String>,
    /// The tool whose answer is rated.
    pub tool: Option<String>,
    pub comment: String,
    /// `api` or `mcp`.
    pub client: String,
    /// The client's network (an IPv4 address or an IPv6 /48), for counting a network's ratings of a
    /// library once.
    pub network: String,
    pub created_at: Timestamp,
}

/// A rating as upstream's client sends it, to `POST /v2/feedback` or as the MCP tool's arguments.
/// Its `query` is accepted and dropped.
#[laravel::input]
#[validate(anyone)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    #[validate(required, max_length(255))]
    pub library_id: String,
    #[validate(required, min_value(0), max_value(5))]
    pub score: i16,
    #[validate(required, max_length(1000))]
    pub comment: String,
    #[validate(one_of(["missing", "outdated", "incorrect", "irrelevant", "other"]))]
    pub issue: Option<String>,
    #[validate(one_of([
        "query-docs", "resolve-library-id", "get-upgrade-guide", "grep-code", "glob-code", "read-code",
        "find-symbol", "diff-code"
    ]))]
    pub tool: Option<String>,
}

pub enum Recorded {
    Yes,
    /// No served library has the ID.
    NotFound,
    /// The client's network sent its day's ratings, of this library or in all.
    Limited {
        retry_after_seconds: u64,
    },
}

/// Stores a validated rating of a served library from `client`, within the daily limits of each of
/// the client's [`networks`]. Control characters in the comment are stored as spaces.
pub async fn record(rating: Rating, client: &str) -> laravel::Result<Recorded> {
    let Ok(id) = rating.library_id.trim().parse::<LibraryId>() else {
        return Ok(Recorded::NotFound);
    };
    let Some((library, _)) = retrieval::served_library(&id.slug()).await? else {
        return Ok(Recorded::NotFound);
    };
    let limits = Limits::current();
    let mut networks = networks();
    for network in &networks {
        for (key, per_day) in [
            (
                format!("feedback:{network}:{}", library.id),
                limits.per_library_per_network_per_day,
            ),
            (format!("feedback:{network}"), limits.per_network_per_day),
        ] {
            if let Err(limited) = rate_limit::attempt(&key, Limit::per_day(per_day.max(1))).await? {
                return Ok(Recorded::Limited {
                    retry_after_seconds: limited.retry_after().as_secs().max(1),
                });
            }
        }
    }
    let network = networks.pop().unwrap_or_default();
    let comment: String = rating
        .comment
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    create!(Feedback {
        library_id: library.id,
        score: rating.score,
        issue: rating.issue,
        tool: rating.tool,
        comment,
        client,
        network,
    })
    .await?;
    Ok(Recorded::Yes)
}

/// The networks the client's ratings are limited by: its IPv4 address, or its IPv6 /64 and the /48
/// around it, one site's, which holds 65,536 /64s. The last is the one they are counted under.
fn networks() -> Vec<String> {
    let ip = laravel::context::get_hidden::<String>("client_ip").and_then(|ip| ip.parse().ok());
    match ip {
        Some(IpAddr::V6(ip)) => {
            let site = Ipv6Addr::from(u128::from(ip) & !(u128::MAX >> 48));
            vec![ondemand::client_network(), format!("{site}/48")]
        }
        _ => vec![ondemand::client_network()],
    }
}
