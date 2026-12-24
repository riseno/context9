use laravel::model::model;
use laravel::time::Timestamp;

/// What a lookup, a submission or a run of a taken-down library is told, for ever.
pub const REASON: &str = "removed at the owner's request";

/// A library removed at its owner's request: neither its ID nor its repository URL is indexed
/// again.
#[model]
pub struct Takedown {
    pub id: u64,
    pub slug: String,
    /// Lowercase, as [`Takedown::covers`] compares it.
    pub repo_url: String,
    /// The operator's own record; everyone else is told [`REASON`].
    pub reason: String,
    /// Who asked, and where: an issue's URL, a report.
    pub requested_by: String,
    /// The operator who took it down; `None` once their account is deleted.
    pub operator_id: Option<u64>,
    pub created_at: Timestamp,
}

impl Takedown {
    /// Whether a takedown names the library ID or the repository URL, case aside.
    pub async fn covers(slug: &str, repo_url: &str) -> laravel::Result<bool> {
        Takedown::query()
            .filter(Takedown::slug.eq(slug.to_lowercase()) | Takedown::repo_url.eq(repo_url.to_lowercase()))
            .exists()
            .await
    }
}
