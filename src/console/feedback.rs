use laravel::console::{Console, command};
use laravel::db;
use laravel::prelude::*;
use laravel::time::ToSpan;

use crate::ingest::register;

/// List agents' ratings of the documentation, newest first.
#[command("feedback:list")]
pub async fn list(
    /// Only this library's, such as `/owner/name`.
    #[arg(long)]
    library: Option<String>,
    /// Only ratings of at most this score.
    #[arg(long, default_value_t = 5)]
    max_score: i16,
    /// Only the last days' ratings, as `30d`.
    #[arg(long, default_value = "30d")]
    since: String,
    #[arg(long, default_value_t = 50)] limit: i64,
    console: &mut Console,
) -> laravel::Result<()> {
    let days: i64 = since
        .strip_suffix('d')
        .and_then(|days| days.parse().ok())
        .ok_or_else(|| laravel::Error::msg(format!("--since takes days, as 30d, got {since}")))?;
    let library = library
        .map(|slug| register::normalize_slug(&slug))
        .transpose()
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    let since = laravel::now().minus(days.days()).timestamp();
    let rows = db::query!(
        "SELECT to_char(f.created_at, 'YYYY-MM-DD HH24:MI') AS at, l.slug, f.score::text AS score,
                COALESCE(f.issue, '') AS issue, COALESCE(f.tool, '') AS tool, f.comment
         FROM feedback f JOIN libraries l ON l.id = f.library_id
         WHERE f.created_at > {since} AND f.score <= {max_score} AND ({library}::text IS NULL OR l.slug = {library})
         ORDER BY f.created_at DESC, f.id DESC
         LIMIT {limit}"
    )
    .select()
    .await?;
    let cells = rows
        .iter()
        .map(|row| {
            let cell = |column: &str| row.try_get::<String>(column);
            Ok([
                cell("at")?,
                cell("slug")?,
                cell("score")?,
                cell("issue")?,
                cell("tool")?,
                cell("comment")?,
            ])
        })
        .collect::<laravel::Result<Vec<[String; 6]>>>()?;
    console.table(["When", "Library", "Score", "Issue", "Tool", "Comment"], cells);
    Ok(())
}
