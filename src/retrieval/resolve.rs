use context9_core::{SearchResult, version};
use laravel::db::{self, Json};

use crate::models::{Library, LibraryOrigin};
use crate::ondemand::{self, Lookup, name, status};

pub const DEFAULT_SEARCH_LIMIT: i64 = 10;
/// The most similar libraries ranked, so one named exactly so is found among others whose titles
/// resemble the name more.
const RANKED: i64 = 50;

/// Active libraries with a served default version whose title or slug resembles `library_name`:
/// first the ones whose ID the name is (`name::names_id`), then the ones whose title it is, as a
/// title is its owner's text and must not outrank the library of that name; within each, operator
/// libraries before on-demand ones, then by trust score, then by how much the title or slug
/// resembles the name. Stars count only through the trust score.
// ponytail: ignores `query`; rank by snippet relevance once names often tie.
pub async fn resolve_libraries(library_name: &str, _query: &str, limit: i64) -> laravel::Result<Vec<SearchResult>> {
    let name = library_name.trim().to_lowercase();
    let pattern = format!("%{}%", escape_like(&name));
    let ranked = limit.max(RANKED);
    let rows = db::query!(
        r#"SELECT l.slug, l.title, l.description, COALESCE(l.default_branch, '') AS branch,
                  to_char(COALESCE(v.indexed_at, v.updated_at), 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS last_update_date,
                  v.total_tokens, v.total_snippets, v.fallback, l.stars, l.trust_score, l.benchmark_score,
                  l.id, l.origin,
                  COALESCE((SELECT json_agg(o.label) FROM library_versions o
                            WHERE o.library_id = l.id AND NOT o.is_default AND o.generation > 0), '[]') AS versions,
                  GREATEST(similarity(lower(l.title), {name}), similarity(l.slug, {name})) AS score
           FROM libraries l
           JOIN library_versions v ON v.library_id = l.id AND v.is_default AND v.generation > 0
           WHERE l.state = 'active'
             AND (GREATEST(similarity(lower(l.title), {name}), similarity(l.slug, {name})) >= 0.2
                  OR l.slug ILIKE {pattern} OR l.title ILIKE {pattern})
           ORDER BY score DESC, v.total_snippets DESC, l.id
           LIMIT {ranked}"#
    )
    .select()
    .await?;

    let mut ranked = rows
        .iter()
        .map(|row| {
            let result = search_result(row)?;
            let tier = if name::names_id(library_name, &result.id) {
                0
            } else if name::is_match(library_name, &result.title, &result.id) {
                1
            } else {
                2
            };
            let on_demand = row.try_get::<LibraryOrigin>("origin")? == LibraryOrigin::OnDemand;
            let similarity: f32 = row.try_get("score")?;
            let id: u64 = row.try_get("id")?;
            Ok((
                (tier, on_demand),
                result.trust_score.unwrap_or(-1.0),
                similarity,
                id,
                result,
            ))
        })
        .collect::<laravel::Result<Vec<_>>>()?;
    ranked.sort_by(|a, b| {
        (a.0.cmp(&b.0))
            .then(b.1.total_cmp(&a.1))
            .then(b.2.total_cmp(&a.2))
            .then(a.3.cmp(&b.3))
    });
    ranked.truncate(usize::try_from(limit).unwrap_or(0));
    Ok(ranked.into_iter().map(|(.., result)| result).collect())
}

/// [`resolve_libraries`], and unless an operator's library has the name as its ID
/// (`name::names_id`; a title is the owner's), an on-demand lookup: a library on its way is listed
/// as `initial` (or `error`), with the wait in its description and `totalSnippets` -1, after the
/// operator's libraries the name matches, which answer now, and before the rest, on-demand ones the
/// lookup resolved away from included; a served library the name resolves to is listed first. Any
/// other lookup (nothing found, refused, over quota, the pending cap reached) lists only
/// the libraries the name is: a near name such as `laravel-aws` for `laravel-gcp` would read as the
/// answer. The lookup is returned too, for the callers to word a quota or capacity stop.
pub async fn resolve_with_on_demand(
    library_name: &str,
    query: &str,
    limit: i64,
) -> laravel::Result<(Vec<SearchResult>, Lookup)> {
    let mut results = resolve_libraries(library_name, query, limit).await?;
    if operator_named(library_name, &results).await? {
        return Ok((results, Lookup::Disabled));
    }
    let lookup = ondemand::request_by_name(library_name).await?;
    let first = match &lookup {
        Lookup::Pending { slug, eta_seconds } => {
            Some(unserved(slug, "initial", status::pending_text(slug, *eta_seconds)))
        }
        Lookup::Failed {
            slug,
            reason,
            retry_in_seconds,
        } => Some(unserved(
            slug,
            "error",
            status::failed_text(slug, reason, *retry_in_seconds),
        )),
        Lookup::Ready(slug) => served_result(slug).await?,
        _ => None,
    };
    match first {
        Some(first) => {
            results.retain(|result| result.id != first.id);
            let at = match lookup {
                Lookup::Ready(_) => 0,
                _ => {
                    let matched = results
                        .iter()
                        .filter(|result| name::is_match(library_name, &result.title, &result.id));
                    let operators = operator_ids(matched).await?;
                    results.sort_by_key(|result| !operators.contains(&result.id));
                    operators.len()
                }
            };
            results.insert(at, first);
            results.truncate(usize::try_from(limit).unwrap_or(usize::MAX).max(1));
        }
        None if lookup != Lookup::Disabled => {
            results.retain(|result| name::is_match(library_name, &result.title, &result.id));
        }
        None => {}
    }
    Ok((results, lookup))
}

/// Whether one of `results` is an operator's library whose ID is `library_name`. An on-demand one
/// is no such answer: its name is looked up again, which costs nothing while an earlier lookup is
/// remembered.
async fn operator_named(library_name: &str, results: &[SearchResult]) -> laravel::Result<bool> {
    let named = results.iter().filter(|result| name::names_id(library_name, &result.id));
    Ok(!operator_ids(named).await?.is_empty())
}

/// The IDs of the operator's libraries among `results`.
async fn operator_ids<'a>(results: impl Iterator<Item = &'a SearchResult>) -> laravel::Result<Vec<String>> {
    let ids: Vec<&str> = results.map(|result| result.id.as_str()).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let operators = Library::query()
        .filter(Library::slug.is_in(ids) & Library::origin.eq(LibraryOrigin::Operator))
        .get()
        .await?;
    Ok(operators.into_iter().map(|library| library.slug).collect())
}

/// A library with nothing served yet, as a result whose description says why.
fn unserved(slug: &str, state: &str, description: String) -> SearchResult {
    let name = slug.rsplit(['/', '~']).next().unwrap_or(slug);
    SearchResult {
        id: slug.to_owned(),
        title: name.to_owned(),
        description,
        branch: String::new(),
        last_update_date: laravel::now()
            .timestamp()
            .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string(),
        state: state.to_owned(),
        total_tokens: 0,
        total_snippets: -1,
        stars: None,
        trust_score: None,
        benchmark_score: None,
        source: None,
        versions: Vec::new(),
    }
}

/// The active library `slug` with a served default version, as [`resolve_libraries`] lists it.
async fn served_result(slug: &str) -> laravel::Result<Option<SearchResult>> {
    let rows = db::query!(
        r#"SELECT l.slug, l.title, l.description, COALESCE(l.default_branch, '') AS branch,
                  to_char(COALESCE(v.indexed_at, v.updated_at), 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS last_update_date,
                  v.total_tokens, v.total_snippets, v.fallback, l.stars, l.trust_score, l.benchmark_score,
                  COALESCE((SELECT json_agg(o.label) FROM library_versions o
                            WHERE o.library_id = l.id AND NOT o.is_default AND o.generation > 0), '[]') AS versions
           FROM libraries l
           JOIN library_versions v ON v.library_id = l.id AND v.is_default AND v.generation > 0
           WHERE l.state = 'active' AND l.slug = {slug}"#
    )
    .select()
    .await?;
    rows.first().map(search_result).transpose()
}

fn search_result(row: &db::Row) -> laravel::Result<SearchResult> {
    let mut description: String = row.try_get("description")?;
    if row.try_get::<bool>("fallback")? {
        description.push_str(" (README and examples only)");
    }
    Ok(SearchResult {
        id: row.try_get("slug")?,
        title: row.try_get("title")?,
        description,
        branch: row.try_get("branch")?,
        last_update_date: row.try_get("last_update_date")?,
        state: "finalized".to_owned(),
        total_tokens: row.try_get("total_tokens")?,
        total_snippets: row.try_get("total_snippets")?,
        stars: row.try_get("stars")?,
        trust_score: row.try_get("trust_score")?,
        benchmark_score: row.try_get("benchmark_score")?,
        source: None,
        versions: {
            let mut versions = row.try_get::<Json<Vec<String>>>("versions")?.0;
            version::sort_newest(&mut versions);
            versions
        },
    })
}

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}
