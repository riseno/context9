//! The trust score: how far an agent may rely on a library, from what is known of it whatever the
//! query. Stored in `libraries.trust_score`, and shown as its Source Reputation class.

use laravel::model::update;
use laravel::prelude::*;

use crate::models::{FoundVia, Library, LibraryVersion};

/// What a library's trust score is made of.
#[derive(Debug, Clone, Copy)]
pub struct Inputs {
    pub stars: Option<i64>,
    pub found_via: FoundVia,
    /// Days since the library was last indexed; `None`: never.
    pub last_indexed_days: Option<f64>,
    /// The default version's.
    pub snippets: i64,
    pub ratings: u32,
    pub mean_rating: f64,
}

/// Fewer ratings than this leave feedback neutral.
const MIN_RATINGS: u32 = 5;

/// `3·stars + 2·provenance + 2·freshness + 1.5·snippets + 1.5·feedback`, each factor in [0, 1], so
/// the score is in [0, 10]: stars and snippets on a log scale that is full at 50,000 and 1,000;
/// provenance 1 for a library an operator added or a registry names, 0.4 for one a GitHub search
/// or its ID found; freshness 1 within 90 days of the last index, falling to 0 at 730; feedback
/// neutral until five ratings, then their mean drawn towards neutral by five neutral ones.
pub fn score(inputs: &Inputs) -> f64 {
    let log = |count: i64, full: f64| unit((count.max(0) as f64).ln_1p() / full.ln_1p());
    let stars = inputs.stars.map_or(0.0, |stars| log(stars, 50_000.0));
    let provenance = match inputs.found_via {
        FoundVia::Operator | FoundVia::Registry => 1.0,
        FoundVia::Search | FoundVia::Id => 0.4,
    };
    let freshness = inputs
        .last_indexed_days
        .map_or(0.0, |days| unit((730.0 - days) / (730.0 - 90.0)));
    let feedback = match inputs.ratings {
        ratings if ratings < MIN_RATINGS => 0.5,
        ratings => {
            let (n, prior) = (f64::from(ratings), f64::from(MIN_RATINGS));
            unit((inputs.mean_rating / 5.0 * n + 0.5 * prior) / (n + prior))
        }
    };
    3.0 * stars + 2.0 * provenance + 2.0 * freshness + 1.5 * log(inputs.snippets, 1000.0) + 1.5 * feedback
}

/// `value` within [0, 1], and NaN as 0.
fn unit(value: f64) -> f64 {
    match value.is_nan() {
        true => 0.0,
        false => value.clamp(0.0, 1.0),
    }
}

/// Scores the library from what is stored of it, and stores the score.
pub async fn recompute(library_id: u64) -> laravel::Result<f64> {
    let mut library = Library::find_or_fail(library_id).await?;
    let snippets = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library_id) & LibraryVersion::is_default.eq(true))
        .first()
        .await?
        .map_or(0, |version| version.total_snippets);
    let now = laravel::now().timestamp();
    let score = score(&Inputs {
        stars: library.stars,
        found_via: library.found_via,
        last_indexed_days: library
            .last_indexed_at
            .map(|at| at.diff_in_seconds(&now) as f64 / 86_400.0),
        snippets,
        ratings: 0,
        mean_rating: 0.0,
    });
    update!(library { trust_score: score }).await?;
    Ok(score)
}

/// [`recompute`] for every library, as freshness decays without a new index. Returns how many.
// ponytail: one query per library; batch the version read if the daily run grows slow.
pub async fn recompute_all() -> laravel::Result<u64> {
    let libraries = Library::query().order_by(Library::id).get().await?;
    for library in &libraries {
        recompute(library.id).await?;
    }
    Ok(libraries.len() as u64)
}
