use context9_core::LibraryId;
use hmac::{Hmac, KeyInit, Mac};
use laravel::db::Transaction;
use laravel::model::{create, model};
use laravel::rate_limit::{self, Limit};
use laravel::time::Timestamp;
use sha2::Sha256;

use crate::config::feedback::Feedback as Limits;
use crate::http::middleware::client_network::hashed_client_network;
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
    /// The client's network (an IPv4 address or an IPv6 /48) as [`network_hash`] keeps it, for
    /// counting a network's ratings of a library once.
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

/// Stores a validated rating of a served library from `client`, within the daily limits of
/// the client's network. Control characters in the comment are stored as spaces.
pub async fn record(rating: Rating, client: &str) -> laravel::Result<Recorded> {
    let Ok(id) = rating.library_id.trim().parse::<LibraryId>() else {
        return Ok(Recorded::NotFound);
    };
    let Some((library, _)) = retrieval::served_library(&id.slug()).await? else {
        return Ok(Recorded::NotFound);
    };
    let limits = Limits::current();
    let network = hashed_client_network();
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

/// A network as the table keeps it: its HMAC-SHA256 under `APP_KEY`, hex, so one network's ratings
/// still group while the table names none, and without the key a guess cannot be checked.
pub fn network_hash(network: &str) -> String {
    let key = laravel::config().app.key.clone().unwrap_or_default();
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(network.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Replaces each network stored as it was (from before networks were hashed) by its [`network_hash`], so it
/// groups with the client's ratings since. A hash is 64 hex digits, which no address is.
pub async fn hash_stored_networks(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let plain = tx
        .query("SELECT DISTINCT network FROM feedback WHERE network !~ '^[0-9a-f]{64}$'")
        .select_as::<String>()
        .await?;
    for network in plain {
        let hashed = network_hash(&network);
        tx.query("UPDATE feedback SET network = $1 WHERE network = $2")
            .bind(hashed)
            .bind(network)
            .statement()
            .await?;
    }
    Ok(())
}
