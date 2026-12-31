//! The steps of indexing one library version. A run writes `generation + 1` and readers only see
//! it once `finalize` flips the version's served generation.

use std::collections::{BTreeMap, HashMap, HashSet};

use context9_parser::{Format, MAX_TITLE_CHARS, ParseOptions, ParsedDoc, SnippetKind, clean};
use laravel::db::{self, values};
use laravel::model::{create, update};
use laravel::{task, workflow};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::embeddings::Embeddings;
use crate::config::ingest::Ingest;
use crate::ingest::embedding::{self, Embedded};
use crate::ingest::host::{self, Host, RepoMeta};
use crate::ingest::repo_config::{self, DocFilter, RepoConfig};
use crate::ingest::source::{self, DocFile, Fetch, OverLimit};
use crate::ingest::versions::{self, Synced};
use crate::ingest::{files, git, includes, license, register, select, title};
use crate::models::{
    Document, IndexRun, Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Snippet, Takedown,
    VersionState, takedown,
};
use crate::ondemand::status;
use crate::retrieval::trust;
use crate::safety::{self, Flag};
use crate::seed::discover;
use crate::workflows::IndexLibraryVersion;

/// What "fetch and parse" staged; persisted as the workflow step's result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Staged {
    pub generation: i32,
    /// Written to the version on finalize, so a failed run leaves the served commit's SHA.
    pub commit_sha: String,
    /// The documentation tree's id at `commit_sha`, written to the version with it.
    #[serde(default)]
    pub docs_oid: Option<String>,
    pub documents: u64,
    pub snippets: u64,
    pub tokens: u64,
    /// Release history snippets indexed, and left out over `INGEST_HISTORY_SNIPPETS`.
    #[serde(default)]
    pub history_kept: u64,
    #[serde(default)]
    pub history_dropped: u64,
    /// What the source skipped or could not read; the run still finalizes.
    #[serde(default)]
    pub warnings: Vec<String>,
    /// Files in formats no reader takes, counted by extension.
    #[serde(default)]
    pub skipped_formats: BTreeMap<String, u64>,
    /// Only the README and examples were staged.
    #[serde(default)]
    pub fallback: bool,
    /// Versions never indexed, such as the ones `previousVersions` added, indexed once this run
    /// finalizes.
    #[serde(default)]
    pub new_versions: Vec<u64>,
    /// Filled in after the embed step, for the run's stats.
    #[serde(default)]
    pub embedding: Embedded,
    /// The source still holds the served commit or content: nothing was staged, and finalize
    /// keeps the served generation.
    #[serde(default)]
    pub unchanged: bool,
    /// The embedding space the snippets' hashes were computed in, and so their vectors' space;
    /// written to the version on finalize.
    #[serde(default = "configured_space")]
    pub embedding_space: String,
    /// How many snippets the screen flagged, by kind; the library's counts once the default
    /// version's run finalizes.
    #[serde(default)]
    pub flags: BTreeMap<String, u64>,
}

/// For a run staged before the space was recorded: it hashed in the bare model, which is the space
/// while `EMBEDDINGS_REQUEST_DIMENSIONS` is unset.
fn configured_space() -> String {
    Embeddings::current().space()
}

const INSERT_CHUNK: usize = 1000;
/// `documents.path` holds at most this.
const MAX_PATH_BYTES: usize = 1024;

/// Fetches the version's documentation and stages its documents and snippets at the next
/// generation, unless `force` is off and the fetch found the served commit (or content digest)
/// again. Only the default version's run speaks for the library: it applies the owner's state,
/// writes the library's metadata and config, and syncs `previousVersions`. Another version's own
/// `context9.json` only filters its files.
pub async fn fetch_and_stage(version_id: u64, run_id: &str, force: bool) -> laravel::Result<Staged> {
    let mut version = LibraryVersion::find_or_fail(version_id).await?;
    let mut library = Library::find_or_fail(version.library_id).await?;
    let generation = version.generation + 1;

    if IndexRun::first_where(IndexRun::workflow_run_id.eq(run_id))
        .await?
        .is_none()
    {
        create!(IndexRun {
            library_version_id: version_id,
            workflow_run_id: run_id,
            stage: "fetch",
            started_at: laravel::now(),
        })
        .await?;
    }
    update!(version {
        state: VersionState::Indexing
    })
    .await?;
    // A retried attempt may have staged part of this generation already.
    Document::query()
        .filter(Document::library_version_id.eq(version_id) & Document::generation.eq(generation))
        .delete()
        .await?;

    refuse_withdrawn(&library).await?;
    if !version.is_default && matches!(library.state, LibraryState::Disallowed | LibraryState::Redirect) {
        return Err(workflow::fatal(laravel::Error::msg(
            "the library is disallowed or moved by its owner",
        )));
    }

    // Worked out on a copy, as `update!` writes only the fields that differ from `library`. The
    // license is found anew each run, the license file's else the host's; when the host's metadata
    // call fails, the last one found stands.
    let mut fresh = Library {
        license: None,
        ..library.clone()
    };
    let metadata_warning = match fresh.kind {
        LibraryKind::Git if version.is_default => {
            fresh.license.clone_from(&library.license);
            apply_metadata(&mut fresh, host::metadata(&library.repo_url).await)
        }
        _ => None,
    };
    let mut fetch = source::fetch(&fresh, &version).await?;
    let discovered = library.origin == LibraryOrigin::Operator && discover::added(&library).await?;
    if let Some(refusal) = licence_refusal(
        &library,
        discovered,
        &version,
        fetch.license.as_deref(),
        fresh.license.as_deref(),
        metadata_warning.is_none(),
    ) {
        if refusal.withdraw {
            let config = library.config.clone();
            withdraw(&mut library, config).await?;
        }
        return Err(workflow::fatal(laravel::Error::msg(refusal.reason)));
    }
    let served = version.commit_sha.as_deref().filter(|sha| !sha.is_empty());
    let unchanged = !force && version.generation > 0 && served == Some(fetch.checkout.commit_sha.as_str());
    fetch.warnings.extend(metadata_warning);
    if version.is_default
        && let Some(config) = &fetch.config
        && let Some(warning) = apply_owner_state(&mut library, config).await?
    {
        fetch.warnings.push(warning);
    }
    if fetch.files.is_empty() {
        return Err(workflow::fatal(laravel::Error::msg("no documentation files found")));
    }
    if !version.is_default {
        return match unchanged {
            true => Ok(unchanged_run(&version, fetch)),
            false => {
                let staged = stage(&library, version_id, &fetch, generation).await;
                refuse_past_caps(&mut library, &version, staged).await
            }
        };
    }
    let default_branch = match version.git_ref {
        None if !fetch.checkout.ref_name.is_empty() => Some(fetch.checkout.ref_name.clone()),
        _ => fresh.default_branch,
    }
    .filter(|branch| branch.len() <= register::MAX_COLUMN_CHARS);
    let (config, rules) = match &fetch.config {
        Some(config) => (
            Some(serde_json::to_value(config)?),
            Some(serde_json::to_value(repo_config::screen_rules(config.rules.clone()))?),
        ),
        None => (library.config.clone(), library.rules.clone()),
    };
    // The source's title and description are the owner's text, screened as snippets are: the
    // description with a NUL shown as the parser shows it, the title on one line of a `string`
    // column. An on-demand library keeps its repository's name, so its owner cannot title it after
    // another library.
    let title = fetch
        .title
        .as_deref()
        .filter(|_| library.origin == LibraryOrigin::Operator)
        .and_then(|title| clean(&safety::screen(title).text, MAX_TITLE_CHARS));
    let description = fetch.description.clone().unwrap_or(fresh.description);
    update!(library {
        title: title.unwrap_or(fresh.title),
        description: safety::screen(&description.replace('\0', "\u{FFFD}")).text,
        license: fetch.license.clone().or(fresh.license),
        stars: fresh.stars,
        repo_created_at: fresh.repo_created_at,
        default_branch,
        config,
        rules
    })
    .await?;

    // An on-demand library indexes its default branch only: its lookup paid for one run, not for
    // every version its owner lists. An operator may add versions to it.
    let mut synced = match (&fetch.config, library.kind, library.origin) {
        (Some(config), LibraryKind::Git, LibraryOrigin::Operator) => versions::sync_config(&library, config).await?,
        (Some(config), LibraryKind::Git, LibraryOrigin::OnDemand) if !config.previous_versions.is_empty() => Synced {
            warnings: vec!["`previousVersions` is not applied to a library added on demand".to_owned()],
            ..Synced::default()
        },
        _ => Synced::default(),
    };
    if library.kind == LibraryKind::Git && Ingest::current().versioned_folders {
        let folders = &fetch.checkout.versioned_folders;
        if library.origin == LibraryOrigin::Operator {
            let added = versions::sync_folders(&library, folders).await?;
            synced.queued = added.queued;
            synced.warnings.extend(added.warnings);
        }
        if !folders.is_empty() {
            let paths: Vec<&str> = folders.iter().map(|folder| folder.path.as_str()).collect();
            let no_version = match library.origin {
                LibraryOrigin::Operator => "",
                LibraryOrigin::OnDemand => "; a library added on demand adds no version for them",
            };
            synced.warnings.push(format!(
                "versioned doc folders left out of the default version: {}{no_version}",
                paths.join(", ")
            ));
        }
    }
    fetch.warnings.extend(synced.warnings);
    let mut staged = match unchanged {
        true => unchanged_run(&version, fetch),
        false => {
            let staged = stage(&library, version_id, &fetch, generation).await;
            refuse_past_caps(&mut library, &version, staged).await?
        }
    };
    staged.new_versions = synced.queued;
    Ok(staged)
}

fn unchanged_run(version: &LibraryVersion, fetch: Fetch) -> Staged {
    Staged {
        generation: version.generation,
        commit_sha: fetch.checkout.commit_sha.clone(),
        docs_oid: fetch.checkout.docs_oid.clone(),
        warnings: fetch.warnings,
        skipped_formats: fetch.checkout.skipped_formats.clone(),
        unchanged: true,
        ..Staged::default()
    }
}

/// Fills the library from its host's metadata: the stars, the license and the repository's creation
/// time, and the default branch and description where the library has none. A failure is a
/// warning, never a failed run, and changes nothing.
pub fn apply_metadata(library: &mut Library, metadata: laravel::Result<RepoMeta>) -> Option<String> {
    let Ok(metadata) = metadata else {
        return Some("could not fetch repository metadata".to_owned());
    };
    if metadata.stars.is_some() {
        library.stars = metadata.stars;
    }
    if metadata.created_at.is_some() {
        library.repo_created_at = metadata.created_at;
    }
    if library.default_branch.is_none() {
        library.default_branch = metadata.default_branch;
    }
    if library.description.is_empty()
        && let Some(description) = metadata.description
    {
        library.description = description;
    }
    library.license = metadata.license;
    None
}

/// Why a gated git library's default run stops, and whether the library is withdrawn.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal {
    pub reason: String,
    pub withdraw: bool,
}

/// The licence gate for the default run of a git library no operator vouched for, added on demand
/// or `discovered`: its licence, the checkout's file else the host's, must be one of the
/// OSI-approved ones [`license::known`] names. A licence named and not known withdraws the library.
/// None named withdraws it only on a first run the host answered; otherwise (a failed metadata
/// call, or a served library) the run stops, what is served stays, and the next run looks again.
/// Libraries an operator chose index under any licence or none.
pub fn licence_refusal(
    library: &Library,
    discovered: bool,
    version: &LibraryVersion,
    detected: Option<&str>,
    host: Option<&str>,
    host_answered: bool,
) -> Option<Refusal> {
    if !(discovered || library.origin == LibraryOrigin::OnDemand)
        || library.kind != LibraryKind::Git
        || !version.is_default
    {
        return None;
    }
    let (reason, withdraw) = match detected.or(host) {
        Some(found) if license::known(found).is_some() => return None,
        Some(found) => (license::not_indexed(Some(found)), true),
        None if version.generation == 0 && host_answered => (license::not_indexed(None), true),
        None => ("the licence could not be confirmed".to_owned(), false),
    };
    Some(Refusal { reason, withdraw })
}

/// Deletes every version's documents and marks the library `Disallowed`, keeping `config`.
pub(crate) async fn withdraw(library: &mut Library, config: Option<serde_json::Value>) -> laravel::Result<()> {
    let versions = LibraryVersion::query().filter(LibraryVersion::library_id.eq(library.id));
    // Snippets cascade with their documents.
    Document::query()
        .filter(Document::library_version_id.is_in(versions.clone().select_column(LibraryVersion::id)))
        .delete()
        .await?;
    // Nothing is served any more: once the library is allowed again, its default run starts
    // every other version afresh.
    update!(versions {
        generation: 0,
        commit_sha: None::<String>,
        docs_oid: None::<String>,
        state: VersionState::Queued,
    })
    .await?;
    update!(library {
        state: LibraryState::Disallowed,
        redirect_to: None::<String>,
        config,
    })
    .await
}

/// Applies the owner's `disallow` and `redirect`, ending the run when either holds, and brings the
/// library back when neither does any more. Either is saved with the config, so a later broken
/// file keeps it. Returns a warning for a `redirect` that can't apply.
async fn apply_owner_state(library: &mut Library, config: &RepoConfig) -> laravel::Result<Option<String>> {
    if config.disallow {
        withdraw(library, Some(serde_json::to_value(config)?)).await?;
        return Err(workflow::fatal(laravel::Error::msg("library disallowed by its owner")));
    }
    let mut warning = None;
    match config.redirect.as_deref().map(register::normalize_slug) {
        Some(Ok(target)) if target != library.slug => {
            update!(library {
                state: LibraryState::Redirect,
                redirect_to: target.as_str(),
                config: Some(serde_json::to_value(config)?),
            })
            .await?;
            return Err(workflow::fatal(laravel::Error::msg(format!(
                "library moved to {target}"
            ))));
        }
        Some(_) => warning = Some("`redirect` is not another library's ID; ignored".to_owned()),
        None => {}
    }
    if matches!(library.state, LibraryState::Disallowed | LibraryState::Redirect) {
        update!(library {
            state: LibraryState::Queued,
            redirect_to: None::<String>
        })
        .await?;
    }
    Ok(warning)
}

/// `result`, unless the stage it is from passed one of the library's caps: that ends
/// the run without another try, and a first run of an on-demand library withdraws it, so no
/// lookup starts it again; a served one keeps serving.
async fn refuse_past_caps<T>(
    library: &mut Library,
    version: &LibraryVersion,
    result: laravel::Result<T>,
) -> laravel::Result<T> {
    let over = match result {
        Err(error) if error.is::<OverLimit>() => error,
        result => return result,
    };
    if library.origin == LibraryOrigin::OnDemand && version.is_default && version.generation == 0 {
        let config = library.config.clone();
        withdraw(library, config).await?;
    }
    Err(workflow::fatal(over))
}

/// Inserts one document row per file and its snippets, with no embeddings yet. Fails, staging
/// nothing, when the files hold no snippets, or as soon as the library would pass one of its
/// caps: more documentation files or bytes (before reading any), or more snippets, counting every
/// generation of its other versions (before inserting the file that passes it).
pub async fn stage(library: &Library, version_id: u64, fetch: &Fetch, generation: i32) -> laravel::Result<Staged> {
    let base = library.repo_url.trim_end_matches('/').trim_end_matches(".git");
    let host = Host::from_url(base);
    let config = Ingest::for_library(library);
    let max_file_bytes = config.max_file_bytes;
    // The sources keep within these, but a docs site's pages come on top of a repository's files.
    source::check_caps(
        &config,
        fetch.files.len(),
        fetch.files.iter().map(|file| file.bytes).sum(),
    )?;
    let mut foreign = match config.index_translations {
        true => HashSet::new(),
        false => foreign_pages(&fetch.files, max_file_bytes).await?,
    };
    // A page under a translation folder the owner lists is indexed whatever it is written in.
    if let Some(repo_config) = &fetch.config {
        let (filter, _) = DocFilter::new(repo_config);
        foreign.retain(|&index| !filter.lists_translation(&fetch.files[index].path));
    }
    let embeddings = Embeddings::current();
    db::transaction(async |_| {
        // Two versions staging at once must not both fit under the cap; the lock ends with the
        // transaction.
        let library_id = library.id;
        db::query!("SELECT pg_advisory_xact_lock(hashtextextended('context9.library.' || {library_id}, 0))")
            .statement()
            .await?;
        let others = LibraryVersion::query()
            .filter(LibraryVersion::library_id.eq(library_id) & LibraryVersion::id.ne(version_id))
            .select_column(LibraryVersion::id);
        let held = Snippet::query()
            .filter(Snippet::library_version_id.is_in(others))
            .count()
            .await?;
        let sha = &fetch.checkout.commit_sha;
        let mut staged = Staged {
            generation,
            commit_sha: sha.clone(),
            docs_oid: fetch.checkout.docs_oid.clone(),
            warnings: fetch.warnings.clone(),
            skipped_formats: fetch.checkout.skipped_formats.clone(),
            fallback: fetch.checkout.fallback,
            embedding_space: embeddings.space(),
            ..Staged::default()
        };
        if !foreign.is_empty() {
            let left_out = format!("left out {} translated files (by their script)", foreign.len());
            staged.warnings.push(left_out);
        }
        let mut history = history_selection(library, &fetch.files, &foreign, &config).await?;
        for (index, file) in fetch.files.iter().enumerate() {
            if foreign.contains(&index) {
                continue;
            }
            // A source may keep a file over the doc file cap, as an OpenAPI spec under its own cap.
            let (abs, max_bytes) = (file.abs.clone(), file.bytes.max(max_file_bytes));
            let (format, path) = (file.format, file.path.clone());
            let (library_title, root) = (library.title.clone(), fetch.checkout.dir.clone());
            let kept = history.remove(&index);
            // Reading, parsing and screening hostile input is blocking work, kept off the worker's
            // async thread.
            let (content_hash, parsed, flags, dropped) = task::spawn_blocking(move || -> laravel::Result<_> {
                let bytes = files::read_bounded(&abs, max_bytes)?;
                let mut text = String::from_utf8_lossy(&bytes).into_owned();
                let mut hashed = bytes;
                if matches!(format, Format::Md | Format::Mdx) {
                    let expanded = includes::expand(&text, &path, |target| {
                        let bytes = files::read_bounded(&root.join(target), includes::MAX_TARGET_BYTES).ok()?;
                        Some(String::from_utf8_lossy(&bytes).into_owned())
                    });
                    // What a page stands for changes with the files it includes.
                    if expanded != text {
                        hashed = expanded.clone().into_bytes();
                        text = expanded;
                    }
                }
                let mut parsed = context9_parser::parse(format, &path, &text, &ParseOptions::default());
                let dropped = kept.map(|kept| {
                    let found = parsed.snippets.len();
                    let mut at = 0..;
                    parsed
                        .snippets
                        .retain(|_| at.next().is_some_and(|at| kept.binary_search(&at).is_ok()));
                    (found - parsed.snippets.len()) as u64
                });
                let flags = screen_parsed(&mut parsed);
                title_untitled(&mut parsed, &path, &library_title);
                Ok((sha256(&hashed), parsed, flags, dropped))
            })
            .await??;
            if let Some(dropped) = dropped {
                staged.history_kept += parsed.snippets.len() as u64;
                staged.history_dropped += dropped;
                // A history file past the budget leaves no empty document.
                if dropped > 0 && parsed.snippets.is_empty() {
                    continue;
                }
            }
            if held + staged.snippets + parsed.snippets.len() as u64 > config.max_library_snippets {
                // A git library's only linked files are its docs site's, which come last: the
                // repository's own docs are never refused for them.
                if library.kind == LibraryKind::Git && file.url.is_some() {
                    staged.warnings.push(format!(
                        "the limit of {} snippets across the library's versions is reached; the remaining docs site pages were left out",
                        config.max_library_snippets
                    ));
                    break;
                }
                return Err(OverLimit(format!(
                    "{} snippets across the library's versions",
                    config.max_library_snippets
                ))
                .into());
            }
            let document = create!(Document {
                library_version_id: version_id,
                generation,
                path: &file.path[..file.path.floor_char_boundary(MAX_PATH_BYTES)],
                kind: file.format.as_str(),
                content_hash,
                bytes: i64::try_from(file.bytes).unwrap_or(i64::MAX),
                title: parsed.title.clone(),
            })
            .await?;

            for (chunk_index, chunk) in parsed.snippets.chunks(INSERT_CHUNK).enumerate() {
                let rows: Vec<_> = chunk
                    .iter()
                    .enumerate()
                    .map(|(index, snippet)| {
                        let source_url = match &file.url {
                            Some(url) => url.clone(),
                            None => host.blob_url(base, sha, &file.path, snippet.anchor.as_deref()),
                        };
                        let position = i32::try_from(chunk_index * INSERT_CHUNK + index).unwrap_or(i32::MAX);
                        values! {
                            library_version_id: version_id,
                            document_id: document.id,
                            generation: generation,
                            kind: match snippet.kind { SnippetKind::Code => "code", SnippetKind::Info => "info" },
                            title: snippet.title.as_str(),
                            description: snippet.description.as_str(),
                            language: snippet.language.clone(),
                            code: snippet.code.clone(),
                            content: snippet.content.as_str(),
                            source_url: source_url,
                            token_count: i32::try_from(snippet.token_count).unwrap_or(i32::MAX),
                            position: position,
                            content_hash: sha256(snippet.content.as_bytes()),
                            embed_hash: embedding::hash(
                                &embeddings,
                                &embedding::text(&snippet.title, &snippet.description, &snippet.content),
                            ),
                        }
                    })
                    .collect();
                db::table("snippets").insert(rows).await?;
            }
            for flag in flags {
                *staged.flags.entry(flag.as_str().to_owned()).or_default() += 1;
            }
            staged.documents += 1;
            staged.snippets += parsed.snippets.len() as u64;
            staged.tokens += parsed
                .snippets
                .iter()
                .map(|snippet| u64::from(snippet.token_count))
                .sum::<u64>();
        }
        if staged.history_dropped > 0 {
            let total = staged.history_kept + staged.history_dropped;
            let capped = format!("release history: kept {} of {total} snippets", staged.history_kept);
            staged.warnings.push(capped);
        }
        if staged.snippets == 0 {
            return Err(workflow::fatal(laravel::Error::msg("no documentation snippets found")));
        }
        Ok(staged)
    })
    .await
}

/// The snippets each release log among `files` keeps ([`select::select_history`]), by file index.
/// The titles are the ones stored, screened and never empty, so a prune of stored documents picks
/// the same.
async fn history_selection(
    library: &Library,
    files: &[DocFile],
    foreign: &HashSet<usize>,
    config: &Ingest,
) -> laravel::Result<HashMap<usize, Vec<usize>>> {
    let logs: Vec<_> = files
        .iter()
        .enumerate()
        .filter(|(index, file)| !foreign.contains(index) && select::is_history(&file.path))
        .map(|(index, file)| {
            let max_bytes = file.bytes.max(config.max_file_bytes);
            (index, file.format, file.path.clone(), file.abs.clone(), max_bytes)
        })
        .collect();
    let (slug, library_title) = (library.slug.clone(), library.title.clone());
    let budget = config.history_snippets;
    task::spawn_blocking(move || {
        let mut indexes = Vec::new();
        let mut titled = Vec::new();
        for (index, format, path, abs, max_bytes) in &logs {
            let bytes = files::read_bounded(abs, *max_bytes)?;
            let text = String::from_utf8_lossy(&bytes);
            let mut parsed = context9_parser::parse(*format, path, &text, &ParseOptions::default());
            screen_parsed(&mut parsed);
            title_untitled(&mut parsed, path, &library_title);
            let titles: Vec<String> = parsed.snippets.into_iter().map(|snippet| snippet.title).collect();
            indexes.push(*index);
            titled.push((path, titles));
        }
        let titled: Vec<(&str, Vec<&str>)> = titled
            .iter()
            .map(|(path, titles)| (path.as_str(), titles.iter().map(String::as_str).collect()))
            .collect();
        let project = slug.rsplit('/').next().unwrap_or_default();
        let selected = select::select_history(project, &titled, budget);
        Ok(indexes
            .into_iter()
            .zip(selected)
            .filter_map(|(index, kept)| Some((index, kept?)))
            .collect())
    })
    .await?
}

/// The indexes of the `files` written mostly in a non-Latin script, translations their paths did
/// not name; none when the root README or most pages are, as that is the library's own language.
/// Examples are code, so they are neither left out nor counted.
async fn foreign_pages(files: &[DocFile], max_file_bytes: u64) -> laravel::Result<HashSet<usize>> {
    let pages: Vec<_> = files
        .iter()
        .enumerate()
        .filter(|(_, file)| file.format != Format::Example)
        .map(|(index, file)| {
            let readme = git::is_root_readme(&file.path);
            (index, readme, file.abs.clone(), file.bytes.max(max_file_bytes))
        })
        .collect();
    task::spawn_blocking(move || {
        let mut foreign = HashSet::new();
        let mut foreign_readme = false;
        for (index, readme, abs, max_bytes) in &pages {
            let bytes = files::read_bounded(abs, *max_bytes)?;
            if select::mostly_foreign_script(&String::from_utf8_lossy(&bytes)) {
                foreign.insert(*index);
                foreign_readme |= readme;
            }
        }
        if foreign_readme || foreign.len() * 2 > pages.len() {
            foreign.clear();
        }
        Ok(foreign)
    })
    .await?
}

/// One slice of the staged generation's embedding, in the space it staged in. A worker restarted
/// with another embedding model or size would put vectors of two spaces in one generation (and
/// reuse ones by hashes of the old space), so the run ends instead; the version keeps serving its
/// last generation, and `library:reembed` indexes it again.
pub async fn embed(version_id: u64, staged: &Staged) -> laravel::Result<Embedded> {
    let space = Embeddings::current().space();
    if space != staged.embedding_space {
        return Err(workflow::fatal(laravel::Error::msg(format!(
            "the embedding space changed from {} to {space} during the run; `library:reembed` indexes the version again",
            staged.embedding_space
        ))));
    }
    embedding::embed_pending(version_id, staged.generation).await
}

/// Serves the staged generation, in its embedding space, and deletes the previous one, in one
/// transaction; an unchanged run keeps the served generation and its `indexed_at`. The default
/// version's run then starts runs for the versions never indexed. The library's trust score is
/// computed afresh.
pub async fn finalize(version_id: u64, staged: &Staged) -> laravel::Result<()> {
    let library_id = db::transaction(async |_| {
        // Locked first, as `review::withdraw` locks it, so a withdrawal lands wholly before this
        // run serves or after.
        let versions = LibraryVersion::query().filter(LibraryVersion::id.eq(version_id));
        let mut library = Library::query()
            .filter(Library::id.is_in(versions.select_column(LibraryVersion::library_id)))
            .lock_for_update()
            .first_or_fail()
            .await?;
        let mut version = LibraryVersion::find_or_fail(version_id).await?;
        refuse_withdrawn(&library).await?;
        if staged.unchanged {
            update!(version {
                docs_oid: staged.docs_oid.clone(),
                state: VersionState::Finalized,
                error: None::<String>,
                check_failures: 0,
                // A version made due while the run was live stays so.
                checked_at: version.checked_at.map(|_| laravel::now().timestamp()),
            })
            .await?;
        } else {
            update!(version {
                generation: staged.generation,
                commit_sha: staged.commit_sha.as_str(),
                docs_oid: staged.docs_oid.clone(),
                state: VersionState::Finalized,
                error: None::<String>,
                total_snippets: i64::try_from(staged.snippets).unwrap_or(i64::MAX),
                total_tokens: i64::try_from(staged.tokens).unwrap_or(i64::MAX),
                fallback: staged.fallback,
                embedding_space: staged.embedding_space.as_str(),
                check_failures: 0,
                indexed_at: laravel::now(),
            })
            .await?;
        }
        // The owner's `disallow` or `redirect` stands until a run finds it gone.
        if !version.is_default {
            update!(library {
                last_indexed_at: laravel::now()
            })
            .await?;
        } else if !matches!(library.state, LibraryState::Disallowed | LibraryState::Redirect) {
            update!(library {
                state: LibraryState::Active,
                last_indexed_at: laravel::now()
            })
            .await?;
        }
        // Started on commit; a retried finalize finds the runs by their key.
        for id in &staged.new_versions {
            IndexLibraryVersion::new(*id).start_once(library.origin).await?;
        }

        // Snippets cascade with their documents.
        if !staged.unchanged {
            Document::query()
                .filter(Document::library_version_id.eq(version_id) & Document::generation.ne(staged.generation))
                .delete()
                .await?;
        }
        // The library's flag counts are its default version's, as served.
        if version.is_default && !staged.unchanged {
            let id = library.id;
            db::query!("DELETE FROM library_flags WHERE library_id = {id}")
                .statement()
                .await?;
            let counts: Vec<_> = staged
                .flags
                .iter()
                .map(|(kind, count)| {
                    let count = i64::try_from(*count).unwrap_or(i64::MAX);
                    values! { library_id: id, kind: kind.as_str(), count: count }
                })
                .collect();
            if !counts.is_empty() {
                db::table("library_flags").insert(counts).await?;
            }
        }

        let runs =
            IndexRun::query().filter(IndexRun::library_version_id.eq(version_id) & IndexRun::finished_at.is_null());
        update!(runs {
            stage: "finalized",
            stats: serde_json::to_value(staged)?,
            finished_at: laravel::now(),
        })
        .await?;
        Ok(version.library_id)
    })
    .await?;
    // A run that indexed is not failed for a score that can be computed again tomorrow.
    if let Err(error) = trust::recompute(library_id).await {
        laravel::report(error);
    }
    Ok(())
}

/// Whether the library is disallowed by an operator, the licence check or a cap, which only its
/// removal ends; the owner's `disallow` is lifted by the first run that finds it gone.
pub(crate) fn withdrawn(library: &Library) -> bool {
    let by_owner = library.config.as_ref().and_then(|config| config.get("disallow"));
    library.state == LibraryState::Disallowed && by_owner.and_then(serde_json::Value::as_bool) != Some(true)
}

/// Ends a run of any version of a library taken down or [`withdrawn`], with the reason its lookups
/// answer (its default version's error): before it fetches, and again before it serves, for a run
/// already going when the library was withdrawn.
async fn refuse_withdrawn(library: &Library) -> laravel::Result<()> {
    let reason = match Takedown::covers(&library.slug, &library.repo_url).await? {
        true => takedown::REASON.to_owned(),
        false if withdrawn(library) => {
            let default = LibraryVersion::query()
                .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(true))
                .first()
                .await?;
            status::reason(default.and_then(|version| version.error).as_deref())
        }
        false => return Ok(()),
    };
    Err(workflow::fatal(laravel::Error::msg(reason)))
}

/// Screens what the document will serve, in place ([`safety::screen`]): its title and each
/// snippet's text, code and fence language. Returns each snippet's flags, a kind once per snippet.
fn screen_parsed(parsed: &mut ParsedDoc) -> Vec<Flag> {
    if let Some(title) = &mut parsed.title {
        *title = safety::screen(title).text;
    }
    let mut flags = Vec::new();
    for snippet in &mut parsed.snippets {
        let mut found = Vec::new();
        let texts = [&mut snippet.title, &mut snippet.description, &mut snippet.content];
        for text in texts.into_iter().chain(&mut snippet.code).chain(&mut snippet.language) {
            let screened = safety::screen(text);
            *text = screened.text;
            found.extend(screened.flags);
        }
        found.sort();
        found.dedup();
        flags.extend(found);
    }
    flags
}

/// Gives every snippet no heading names a title ([`title::fallback_title`]), after screening, which
/// can empty a title of hidden characters; the path and the library's title are screened too.
fn title_untitled(parsed: &mut ParsedDoc, path: &str, library_title: &str) {
    let front_page = title::is_root_index(path).then(|| safety::screen(library_title).text);
    let fallback = title::fallback_title(
        parsed.title.as_deref().or(front_page.as_deref()),
        &safety::screen(path).text,
    );
    for snippet in &mut parsed.snippets {
        if snippet.title.trim().is_empty() {
            snippet.title.clone_from(&fallback);
        }
    }
}

/// Marks the version's last run failed and deletes what it staged. The served generation, if
/// any, keeps serving. The failure counts toward the refresh backoff.
pub async fn fail(version_id: u64, message: &str) -> laravel::Result<()> {
    let Some(mut version) = LibraryVersion::find(version_id).await? else {
        return Ok(());
    };
    // Snippets cascade with their documents.
    Document::query()
        .filter(Document::library_version_id.eq(version_id) & Document::generation.gt(version.generation))
        .delete()
        .await?;
    update!(version {
        state: VersionState::Error,
        error: message,
        check_failures: version.check_failures.saturating_add(1),
    })
    .await?;
    let runs = IndexRun::query().filter(IndexRun::library_version_id.eq(version_id) & IndexRun::finished_at.is_null());
    update!(runs {
        stage: "failed",
        error: message,
        finished_at: laravel::now()
    })
    .await?;
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
