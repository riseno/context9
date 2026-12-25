//! The trust score: how far an agent may rely on a library, from what is known of it whatever the
//! query. Stored in `libraries.trust_score`, and shown as its Source Reputation class.

use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::ToSpan;

use crate::models::{FoundVia, Library, LibraryVersion};
use crate::observability::ops;

/// What a library's trust score is made of.
#[derive(Debug, Clone, Copy)]
pub struct Inputs {
    pub stars: Option<i64>,
    pub found_via: FoundVia,
    /// Days since the library was last indexed; `None`: never.
    pub last_indexed_days: Option<f64>,
    /// Days since its repository was created; `None`: not known.
    pub repo_age_days: Option<f64>,
    /// The default version's.
    pub snippets: i64,
    pub ratings: u32,
    pub mean_rating: f64,
}

/// Fewer ratings than this leave feedback neutral.
const MIN_RATINGS: u32 = 5;
/// A network's ratings of a library that count, its newest, so one client cannot outvote others.
const COUNTED_PER_NETWORK: i64 = 3;

/// `4.5·stars + 2·age + 1·snippets + 1.5·operator + 1·owner`, each factor in [0, 1], so the score
/// is in [0, 10], weighted to what a library's owner cannot set: stars on a log scale full at
/// 50,000; the repository's age, full at three years (0.5 while not known); snippets on a log
/// scale full at 50, so a flood of short sections buys nothing; and 1 when an operator added it.
/// What an owner can move is worth one point together: 0.4 when a registry names the repository,
/// 0.3 freshness (full within a year of the last index, 0 at two years, so a push buys nothing
/// but staying current) and 0.3 feedback (neutral until five ratings, then their mean drawn towards
/// neutral by five neutral ones).
pub fn score(inputs: &Inputs) -> f64 {
    let log = |count: i64, full: f64| unit((count.max(0) as f64).ln_1p() / full.ln_1p());
    let stars = inputs.stars.map_or(0.0, |stars| log(stars, 50_000.0));
    let age = inputs.repo_age_days.map_or(0.5, |days| unit(days / (3.0 * 365.0)));
    let operator = f64::from(u8::from(inputs.found_via == FoundVia::Operator));
    let registry = f64::from(u8::from(inputs.found_via == FoundVia::Registry));
    let freshness = inputs
        .last_indexed_days
        .map_or(0.0, |days| unit((730.0 - days) / (730.0 - 365.0)));
    let feedback = match inputs.ratings {
        ratings if ratings < MIN_RATINGS => 0.5,
        ratings => {
            let (n, prior) = (f64::from(ratings), f64::from(MIN_RATINGS));
            unit((inputs.mean_rating / 5.0 * n + 0.5 * prior) / (n + prior))
        }
    };
    let owner = 0.4 * registry + 0.3 * freshness + 0.3 * feedback;
    4.5 * stars + 2.0 * age + log(inputs.snippets, 50.0) + 1.5 * operator + owner
}

/// `value` within [0, 1], and NaN as 0.
fn unit(value: f64) -> f64 {
    match value.is_nan() {
        true => 0.0,
        false => value.clamp(0.0, 1.0),
    }
}

/// Scores the library from what is stored of it, its ratings of the last year included, and
/// stores the score.
pub async fn recompute(library_id: u64) -> laravel::Result<f64> {
    let mut library = Library::find_or_fail(library_id).await?;
    let snippets = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library_id) & LibraryVersion::is_default.eq(true))
        .first()
        .await?
        .map_or(0, |version| version.total_snippets);
    let now = laravel::now().timestamp();
    let since = laravel::now().minus(365.days()).timestamp();
    let rated = db::query!(
        "SELECT count(*) AS ratings, COALESCE(avg(score), 0)::float8 AS mean FROM (
             SELECT score, row_number() OVER (PARTITION BY network ORDER BY created_at DESC, id DESC) AS nth
             FROM feedback WHERE library_id = {library_id} AND created_at > {since}
         ) counted
         WHERE nth <= {COUNTED_PER_NETWORK}"
    )
    .select()
    .await?;
    let (ratings, mean_rating) = match rated.first() {
        Some(row) => (row.try_get::<i64>("ratings")?, row.try_get::<f64>("mean")?),
        None => (0, 0.0),
    };
    let score = score(&Inputs {
        stars: library.stars,
        found_via: library.found_via,
        last_indexed_days: library
            .last_indexed_at
            .map(|at| at.diff_in_seconds(&now) as f64 / 86_400.0),
        repo_age_days: library
            .repo_created_at
            .map(|at| at.diff_in_seconds(&now) as f64 / 86_400.0),
        snippets,
        ratings: u32::try_from(ratings).unwrap_or(u32::MAX),
        mean_rating,
    });
    update!(library { trust_score: score }).await?;
    Ok(score)
}

/// [`recompute`] for every library, as freshness decays without a new index. Returns how many it
/// scored; a library that fails, such as one removed mid-run, is logged, skipped and counted for
/// the operator (`ops::snapshot`), so it leaves the others scored.
// ponytail: one query per library; batch the version read if the daily run grows slow.
pub async fn recompute_all() -> laravel::Result<u64> {
    let libraries = Library::query().order_by(Library::id).get().await?;
    let mut scored = 0;
    for library in &libraries {
        match recompute(library.id).await {
            Ok(_) => scored += 1,
            Err(error) => tracing::warn!(library = library.id, %error, "trust score not recomputed"),
        }
    }
    let failed = libraries.len() as u64 - scored;
    if failed > 0 {
        tracing::warn!(failed, scored, "some trust scores were not recomputed");
    }
    ops::note_trust_failures(failed).await;
    Ok(scored)
}
