//! Removes from already indexed versions what a fresh index would leave out: release history past
//! the budget, and translated pages. Nothing a fresh index would keep is removed: wherever the
//! stored rows cannot tell what ingest saw (the raw files, the whole tree), the page stays.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::console::{Console, command};
use laravel::db::{self, DatabaseError, Json};

use crate::config::ingest::Ingest;
use crate::ingest::git::is_root_readme;
use crate::ingest::register;
use crate::ingest::repo_config::{DocFilter, RepoConfig};
use crate::ingest::select::{self, Class};
use crate::models::{Library, LibraryKind, LibraryState, LibraryVersion, Takedown};

/// Documents handled per transaction.
const BATCH: u64 = 500;
/// How many folders a dry run names for each library.
const FOLDERS: usize = 10;
/// How many snippet rows are measured to estimate the bytes of those removed.
const SAMPLE: usize = 1000;
/// Postgres' `lock_not_available`.
const LOCK_NOT_AVAILABLE: &str = "55P03";

/// Remove release history snippets past the budget from indexed libraries. A dry run without
/// --apply.
#[command("library:prune-history")]
pub async fn prune_history(
    /// The library ID, such as `/owner/name` (default: every library).
    slug: Option<String>,
    /// Delete; without it nothing changes.
    #[arg(long)]
    apply: bool,
    /// History snippets kept per library version (default: INGEST_HISTORY_SNIPPETS).
    #[arg(long = "keep")]
    keep: Option<u64>,
    /// Documents per transaction (default: 500).
    #[arg(long = "batch")]
    batch: Option<u64>,
    console: &mut Console,
) -> laravel::Result<()> {
    let keep = keep.unwrap_or_else(|| Ingest::current().history_snippets);
    prune(slug, apply, batch, Rule::History { keep }, console).await
}

/// Remove translated pages from indexed libraries that have the same docs in English. A dry run
/// without --apply.
#[command("library:prune-translations")]
pub async fn prune_translations(
    /// The library ID, such as `/owner/name` (default: every library).
    slug: Option<String>,
    /// Delete; without it nothing changes.
    #[arg(long)]
    apply: bool,
    /// Documents per transaction (default: 500).
    #[arg(long = "batch")]
    batch: Option<u64>,
    console: &mut Console,
) -> laravel::Result<()> {
    if Ingest::current().index_translations {
        console.info("INGEST_INDEX_TRANSLATIONS is set, so a fresh index keeps translations: nothing to remove.");
        return Ok(());
    }
    prune(slug, apply, batch, Rule::Translations, console).await
}

#[derive(Clone, Copy)]
enum Rule {
    History { keep: u64 },
    Translations,
}

/// A served document and its snippets, in position order.
struct Doc {
    id: i64,
    path: String,
    snippets: Vec<i64>,
    titles: Vec<String>,
    /// The start of its text as stored, and of its prose alone, to tell its script.
    text: String,
    prose: String,
}

/// The snippets to delete, by document; a document left with none goes too.
type Removals = Vec<(i64, Vec<i64>)>;

async fn prune(
    slug: Option<String>,
    apply: bool,
    batch: Option<u64>,
    rule: Rule,
    console: &mut Console,
) -> laravel::Result<()> {
    let batch = usize::try_from(batch.unwrap_or(BATCH).max(1)).unwrap_or(usize::MAX);
    let libraries = match slug {
        Some(slug) => {
            let slug = register::normalize_slug(&slug).map_err(|error| laravel::Error::msg(error.to_string()))?;
            vec![Library::query().filter(Library::slug.eq(&slug)).first_or_fail().await?]
        }
        None => Library::query().order_by(Library::id).get().await?,
    };
    let (mut total, mut total_bytes, mut skipped) = (0, 0, 0);
    for library in libraries {
        let slug = &library.slug;
        if matches!(library.state, LibraryState::Disallowed | LibraryState::Redirect)
            || Takedown::covers(slug, &library.repo_url).await?
        {
            console.info(format!("{slug}: skipped, disallowed, moved or taken down"));
            continue;
        }
        let versions = LibraryVersion::query()
            .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::generation.gt(0))
            .order_by(LibraryVersion::id)
            .get()
            .await?;
        let (mut found, mut bytes) = (0, 0);
        let mut folders = BTreeMap::new();
        for version in versions {
            let name = format!("{slug}@{}", version.label);
            if staged(&version).await? {
                console.info(format!(
                    "{name}: skipped, a newer generation is staged (run again once it is indexed)"
                ));
                skipped += 1;
                continue;
            }
            let docs = load(&version).await?;
            let (removals, note) = match rule {
                Rule::History { keep } => history(&library, &docs, keep),
                Rule::Translations => {
                    let found = translations(&library, &docs);
                    let removals = docs
                        .iter()
                        .filter(|doc| found.removable.contains(&doc.id))
                        .map(|doc| (doc.id, doc.snippets.clone()))
                        .collect();
                    (removals, found.note)
                }
            };
            if let Some(note) = note {
                console.info(format!("{name}: {note}"));
            }
            let ids: Vec<i64> = removals.iter().flat_map(|(_, ids)| ids.iter().copied()).collect();
            if removals.is_empty() {
                continue;
            }
            if ids.len() == docs.iter().map(|doc| doc.snippets.len()).sum::<usize>() {
                console.info(format!("{name}: skipped, it would be left with no snippets"));
                continue;
            }
            let size = row_bytes(&ids).await?;
            if !apply {
                let paths: HashMap<i64, &str> = docs.iter().map(|doc| (doc.id, doc.path.as_str())).collect();
                for (document, gone) in &removals {
                    *folders.entry(folder(paths[document]).to_owned()).or_insert(0) += gone.len();
                }
                found += ids.len() as u64;
                bytes += size;
                continue;
            }
            let mut deleted = 0;
            for chunk in removals.chunks(batch) {
                match delete(&version, chunk).await {
                    Ok(Some(count)) => deleted += count,
                    Ok(None) => {
                        console.info(format!("{name}: stopped, it was indexed again meanwhile; run again"));
                        skipped += 1;
                        break;
                    }
                    Err(error) if is_busy(&error) => {
                        console.info(format!("{name}: busy (an index run holds its lock); run again later"));
                        skipped += 1;
                        break;
                    }
                    Err(error) => return Err(error),
                }
            }
            found += deleted;
            bytes += size * deleted / ids.len().max(1) as u64;
        }
        if found > 0 {
            let verb = if apply { "removed" } else { "would remove" };
            console.line(format!("{slug}: {verb} {found} snippets ({})", megabytes(bytes)));
        }
        if !folders.is_empty() {
            console.line(format!("  from {}", largest(folders)));
        }
        total += found;
        total_bytes += bytes;
    }
    let size = megabytes(total_bytes);
    let again = match skipped {
        0 => String::new(),
        _ => format!("; skipped {skipped} versions (busy, staged or indexed again), run again for them"),
    };
    let done = match apply {
        true => format!("freed {total} snippets ({size} of rows; the file shrinks only after VACUUM FULL)"),
        false => format!("would remove {total} snippets ({size} of rows); run with --apply to delete them"),
    };
    console.line(done + &again);
    Ok(())
}

/// The folder a page is listed under: as far as the first directory named after a language, else
/// the page's own.
fn folder(path: &str) -> &str {
    let Some((dirs, _)) = path.rsplit_once('/') else {
        return "the root";
    };
    let ends = dirs.match_indices('/').map(|(at, _)| at).chain([dirs.len()]);
    let mut start = 0;
    for end in ends {
        if select::is_language_dir(&dirs[start..end]) {
            return &dirs[..end];
        }
        start = end + 1;
    }
    dirs
}

/// The [`FOLDERS`] losing the most snippets, with their counts.
fn largest(folders: BTreeMap<String, usize>) -> String {
    let mut folders: Vec<_> = folders.into_iter().collect();
    folders.sort_by_key(|&(_, count)| Reverse(count));
    let more = folders.len().saturating_sub(FOLDERS);
    let listed: Vec<String> = folders
        .iter()
        .take(FOLDERS)
        .map(|(folder, count)| format!("{folder} ({count})"))
        .collect();
    match more {
        0 => listed.join(", "),
        _ => format!("{} and {more} more folders", listed.join(", ")),
    }
}

fn megabytes(bytes: u64) -> String {
    format!("about {:.1} MB", bytes as f64 / 1_000_000.0)
}

/// Whether the version has documents of a generation other than the one it serves.
async fn staged(version: &LibraryVersion) -> laravel::Result<bool> {
    let (id, generation) = (version.id, version.generation);
    Ok(db::query!(
        "SELECT EXISTS (SELECT 1 FROM documents WHERE library_version_id = {id} AND generation <> {generation})"
    )
    .scalar::<bool>()
    .await?
    .unwrap_or(false))
}

async fn load(version: &LibraryVersion) -> laravel::Result<Vec<Doc>> {
    let (id, generation) = (version.id, version.generation);
    let rows = db::query!(
        "SELECT d.id, d.path,
                COALESCE(json_agg(s.id ORDER BY s.position, s.id) FILTER (WHERE s.id IS NOT NULL), '[]') AS snippets,
                COALESCE(json_agg(s.title ORDER BY s.position, s.id) FILTER (WHERE s.id IS NOT NULL), '[]') AS titles,
                COALESCE(left(string_agg(s.title || E'\\n' || s.content, E'\\n' ORDER BY s.position, s.id), 4000), '') AS text,
                COALESCE(left(string_agg(s.content, E'\\n' ORDER BY s.position, s.id)
                              FILTER (WHERE s.kind = 'info'), 4000), '') AS prose
         FROM documents d LEFT JOIN snippets s ON s.document_id = d.id
         WHERE d.library_version_id = {id} AND d.generation = {generation}
         GROUP BY d.id ORDER BY d.path, d.id"
    )
    .select()
    .await?;
    rows.iter()
        .map(|row| {
            Ok(Doc {
                id: row.try_get("id")?,
                path: row.try_get("path")?,
                snippets: row.try_get::<Json<Vec<i64>>>("snippets")?.0,
                titles: row.try_get::<Json<Vec<String>>>("titles")?.0,
                text: row.try_get("text")?,
                prose: row.try_get("prose")?,
            })
        })
        .collect()
}

struct Translations {
    /// Documents a fresh index leaves out as translated.
    removable: HashSet<i64>,
    /// Documents to leave as they are and out of every count: test and generated files a fresh
    /// index leaves out, and translations that cannot be decided from what is stored.
    aside: HashSet<i64>,
    note: Option<String>,
}

/// `git::sift`'s path rules on a stored version: a git repository's files only, not its docs
/// site's pages (`site/`). `pipeline::foreign_pages` is left to a re-index: it judges the raw file,
/// and the stored text is not that.
fn translations(library: &Library, docs: &[Doc]) -> Translations {
    let mut found = Translations {
        removable: HashSet::new(),
        aside: HashSet::new(),
        note: None,
    };
    let config: RepoConfig = library
        .config
        .clone()
        .and_then(|config| serde_json::from_value(config).ok())
        .unwrap_or_default();
    let (filter, _) = DocFilter::new(&config);
    let repo_file = |doc: &Doc| library.kind == LibraryKind::Git && !doc.path.starts_with("site/");
    let (mut translated, mut others) = (Vec::new(), 0);
    for doc in docs.iter().filter(|doc| repo_file(doc)) {
        match select::classify(&doc.path) {
            Class::Translation if !filter.lists_translation(&doc.path) => translated.push(doc.id),
            Class::Fixture | Class::Generated if !filter.lists(&doc.path) => {
                found.aside.insert(doc.id);
            }
            _ => others += 1,
        }
    }
    let readmes: Vec<&Doc> = docs.iter().filter(|doc| is_root_readme(&doc.path)).collect();
    if !translated.is_empty() {
        if readmes.iter().any(|doc| reads_foreign(doc)) || others == 0 {
            found.note = Some("kept translated paths: the library has no English docs".to_owned());
        } else if readmes.is_empty() || readmes.iter().any(|doc| doc.text.is_empty()) {
            found.aside.extend(translated);
            found.note = Some("kept translated paths: no root README is indexed to tell its language".to_owned());
        } else {
            found.removable.extend(translated);
        }
    }
    found
}

/// Whether the stored text or its prose alone is mostly in a non-Latin script; either is enough to
/// keep a page, as the raw file may read either way.
fn reads_foreign(doc: &Doc) -> bool {
    select::mostly_foreign_script(&doc.text) || select::mostly_foreign_script(&doc.prose)
}

/// The release history past `keep` snippets, chosen as `stage` chooses it, among the documents a
/// fresh index would hold.
fn history(library: &Library, docs: &[Doc], keep: u64) -> (Removals, Option<String>) {
    let found = match Ingest::current().index_translations {
        true => None,
        false => Some(translations(library, docs)),
    };
    let held: Vec<&Doc> = docs
        .iter()
        .filter(|doc| {
            found
                .as_ref()
                .is_none_or(|found| !found.removable.contains(&doc.id) && !found.aside.contains(&doc.id))
        })
        // A fresh index may leave these out by their script; uncounted and untouched is safe either way.
        .filter(|doc| !reads_foreign(doc))
        .collect();
    let files: Vec<(&str, Vec<&str>)> = held
        .iter()
        .map(|doc| (doc.path.as_str(), doc.titles.iter().map(String::as_str).collect()))
        .collect();
    let project = library.slug.rsplit('/').next().unwrap_or_default();
    let removals = held
        .iter()
        .zip(select::select_history(project, &files, keep))
        .filter_map(|(doc, kept)| {
            let kept = kept?;
            let gone: Vec<i64> = doc
                .snippets
                .iter()
                .enumerate()
                .filter(|(at, _)| kept.binary_search(at).is_err())
                .map(|(_, id)| *id)
                .collect();
            (!gone.is_empty()).then_some((doc.id, gone))
        })
        .collect();
    (removals, None)
}

/// The estimated bytes of the snippet rows `ids`, from a sample of them.
async fn row_bytes(ids: &[i64]) -> laravel::Result<u64> {
    let sample: Vec<i64> = ids.iter().copied().step_by(ids.len().div_ceil(SAMPLE).max(1)).collect();
    let average = db::query!(
        "SELECT avg(pg_column_size(s.*))::bigint FROM snippets s
         WHERE id IN (SELECT jsonb_array_elements_text({sample}::jsonb)::bigint)"
    )
    .scalar::<i64>()
    .await?
    .unwrap_or(0);
    Ok(u64::try_from(average).unwrap_or(0) * ids.len() as u64)
}

/// Deletes one batch in a transaction of its own, under the lock `stage` takes and the row lock
/// `finalize` takes, and returns how many snippets went; `None` when the version moved on since
/// the batch was chosen.
async fn delete(version: &LibraryVersion, batch: &[(i64, Vec<i64>)]) -> laravel::Result<Option<u64>> {
    let (version_id, library_id, generation) = (version.id, version.library_id, version.generation);
    let documents: Vec<i64> = batch.iter().map(|(document, _)| *document).collect();
    let ids: Vec<i64> = batch.iter().flat_map(|(_, ids)| ids.iter().copied()).collect();
    db::transaction(async |_| {
        db::query!("SET LOCAL lock_timeout = '5s'").statement().await?;
        db::query!("SELECT pg_advisory_xact_lock(hashtextextended('context9.library.' || {library_id}, 0))")
            .statement()
            .await?;
        Library::query()
            .filter(Library::id.eq(library_id))
            .lock_for_update()
            .first_or_fail()
            .await?;
        let current = LibraryVersion::find_or_fail(version_id).await?;
        if current.generation != generation || staged(&current).await? {
            return Ok(None);
        }
        let deleted = db::query!(
            "DELETE FROM snippets WHERE library_version_id = {version_id}
                 AND id IN (SELECT jsonb_array_elements_text({ids}::jsonb)::bigint)"
        )
        .delete()
        .await?;
        db::query!(
            "DELETE FROM documents d WHERE d.id IN (SELECT jsonb_array_elements_text({documents}::jsonb)::bigint)
             AND NOT EXISTS (SELECT 1 FROM snippets s WHERE s.document_id = d.id)"
        )
        .delete()
        .await?;
        db::query!(
            "UPDATE library_versions SET (total_snippets, total_tokens) =
                 (SELECT count(*), COALESCE(sum(token_count), 0)::bigint FROM snippets
                  WHERE library_version_id = {version_id} AND generation = {generation})
             WHERE id = {version_id}"
        )
        .update()
        .await?;
        Ok(Some(deleted))
    })
    .await
}

fn is_busy(error: &laravel::Error) -> bool {
    error
        .downcast_ref::<DatabaseError>()
        .and_then(|error| error.as_server_error())
        .is_some_and(|server| server.code.as_deref() == Some(LOCK_NOT_AVAILABLE))
}
