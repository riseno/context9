use context9_core::{SearchResult, version};
use laravel::db::{self, Json};

pub const DEFAULT_SEARCH_LIMIT: i64 = 10;

/// Active libraries with a served default version whose title or slug resembles `library_name`,
/// best match first.
// ponytail: ranks by name alone and ignores `query`; rank by snippet relevance once names often tie.
pub async fn resolve_libraries(library_name: &str, _query: &str, limit: i64) -> laravel::Result<Vec<SearchResult>> {
    let name = library_name.trim().to_lowercase();
    let pattern = format!("%{}%", escape_like(&name));
    let rows = db::query!(
        r#"SELECT l.slug, l.title, l.description, COALESCE(l.default_branch, '') AS branch,
                  to_char(COALESCE(v.indexed_at, v.updated_at), 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS last_update_date,
                  v.total_tokens, v.total_snippets, v.fallback, l.stars, l.trust_score,
                  COALESCE((SELECT json_agg(o.label) FROM library_versions o
                            WHERE o.library_id = l.id AND NOT o.is_default AND o.generation > 0), '[]') AS versions,
                  GREATEST(similarity(lower(l.title), {name}), similarity(l.slug, {name})) AS score
           FROM libraries l
           JOIN library_versions v ON v.library_id = l.id AND v.is_default AND v.generation > 0
           WHERE l.state = 'active'
             AND (GREATEST(similarity(lower(l.title), {name}), similarity(l.slug, {name})) >= 0.2
                  OR l.slug ILIKE {pattern} OR l.title ILIKE {pattern})
           ORDER BY score DESC, v.total_snippets DESC, l.id
           LIMIT {limit}"#
    )
    .select()
    .await?;

    rows.iter()
        .map(|row| {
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
                benchmark_score: None,
                source: None,
                versions: {
                    let mut versions = row.try_get::<Json<Vec<String>>>("versions")?.0;
                    version::sort_newest(&mut versions);
                    versions
                },
            })
        })
        .collect()
}

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}
