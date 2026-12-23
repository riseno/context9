//! The steps of indexing one library version. A run writes `generation + 1` and readers only see
//! it once `finalize` flips the version's served generation.

use std::path::Path;

use context9_parser::{ParseOptions, SnippetKind, parse_markdown};
use laravel::db::{self, Vector, values};
use laravel::model::{create, update};
use laravel::workflow;
use laravel_ai::{Embedder, Input};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::ingest::Ingest;
use crate::ingest::git::{self, Checkout, DocFile};
use crate::ingest::{files, license};
use crate::models::{Document, IndexRun, Library, LibraryState, LibraryVersion, Snippet, VersionState};

/// What "fetch and parse" staged; persisted as the workflow step's result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Staged {
    pub generation: i32,
    /// Written to the version on finalize, so a failed run leaves the served commit's SHA.
    pub commit_sha: String,
    pub documents: u64,
    pub snippets: u64,
    pub tokens: u64,
}

const EMBED_BATCH: u64 = 64;
// ponytail: a character cap keeps CPU embedding time bounded; nomic-embed-text truncates at 2048 tokens anyway.
const MAX_EMBED_CHARS: usize = 6000;
const INSERT_CHUNK: usize = 1000;

/// Clones the version's ref and stages its documents and snippets at the next generation.
pub async fn fetch_and_stage(version_id: u64, run_id: &str) -> laravel::Result<Staged> {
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

    let checkout = git::clone_shallow(&library.repo_url, version.git_ref.as_deref()).await?;
    let files = git::doc_files(&checkout)?;
    if files.is_empty() {
        return Err(workflow::fatal(laravel::Error::msg("no documentation files found")));
    }

    let description = match files.iter().find(|file| file.path.eq_ignore_ascii_case("README.md")) {
        Some(readme) if library.description.is_empty() => readme_summary(&readme.abs).unwrap_or_default(),
        _ => library.description.clone(),
    };
    let default_branch = match version.git_ref {
        None => Some(checkout.ref_name.clone()),
        Some(_) => library.default_branch.clone(),
    };
    update!(library {
        license: license::detect(&checkout.dir),
        description,
        default_branch
    })
    .await?;

    stage(&library, version_id, &checkout, &files, generation).await
}

/// Inserts one document row per file and its snippets, with no embeddings yet. Fails, staging
/// nothing, when the files hold no snippets.
pub async fn stage(
    library: &Library,
    version_id: u64,
    checkout: &Checkout,
    files: &[DocFile],
    generation: i32,
) -> laravel::Result<Staged> {
    let base = library.repo_url.trim_end_matches('/').trim_end_matches(".git");
    let max_file_bytes = Ingest::current().max_file_bytes;
    db::transaction(async |_| {
        let mut staged = Staged {
            generation,
            commit_sha: checkout.commit_sha.clone(),
            ..Staged::default()
        };
        for file in files {
            let bytes = files::read_bounded(&file.abs, max_file_bytes)?;
            // ponytail: parses on the worker's async thread; move to spawn_blocking if large docs stall it.
            let parsed = parse_markdown(&String::from_utf8_lossy(&bytes), &ParseOptions::default());
            let document = create!(Document {
                library_version_id: version_id,
                generation,
                path: &file.path,
                kind: "md",
                content_hash: sha256(&bytes),
                bytes: i64::try_from(file.bytes).unwrap_or(i64::MAX),
                title: parsed.title.clone(),
            })
            .await?;

            let page = format!("{base}/blob/{}/{}", checkout.commit_sha, file.path);
            for (chunk_index, chunk) in parsed.snippets.chunks(INSERT_CHUNK).enumerate() {
                let rows: Vec<_> = chunk
                    .iter()
                    .enumerate()
                    .map(|(index, snippet)| {
                        let source_url = match &snippet.anchor {
                            Some(anchor) => format!("{page}#{anchor}"),
                            None => page.clone(),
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
                        }
                    })
                    .collect();
                db::table("snippets").insert(rows).await?;
            }
            staged.documents += 1;
            staged.snippets += parsed.snippets.len() as u64;
            staged.tokens += parsed
                .snippets
                .iter()
                .map(|snippet| u64::from(snippet.token_count))
                .sum::<u64>();
        }
        if staged.snippets == 0 {
            return Err(workflow::fatal(laravel::Error::msg("no documentation snippets found")));
        }
        Ok(staged)
    })
    .await
}

/// Embeds the generation's snippets that have no embedding yet; safe to re-run. Returns the count.
pub async fn embed_pending(version_id: u64, generation: i32, embedder: &Embedder) -> laravel::Result<u64> {
    let mut embedded = 0;
    loop {
        let batch = Snippet::query()
            .filter(
                Snippet::library_version_id.eq(version_id)
                    & Snippet::generation.eq(generation)
                    & Snippet::embedding.is_null(),
            )
            .order_by(Snippet::id)
            .limit(EMBED_BATCH)
            .get()
            .await?;
        if batch.is_empty() {
            return Ok(embedded);
        }
        let texts: Vec<String> = batch.iter().map(embedding_text).collect();
        let vectors = embedder.embed(&texts, Input::Document).await?;
        for (mut snippet, vector) in batch.into_iter().zip(vectors) {
            update!(snippet {
                embedding: Vector::from(vector)
            })
            .await?;
            embedded += 1;
        }
    }
}

/// Serves the staged generation and deletes the previous one, in one transaction.
pub async fn finalize(version_id: u64, staged: &Staged) -> laravel::Result<()> {
    db::transaction(async |_| {
        let mut version = LibraryVersion::find_or_fail(version_id).await?;
        update!(version {
            generation: staged.generation,
            commit_sha: staged.commit_sha.as_str(),
            state: VersionState::Finalized,
            error: None::<String>,
            total_snippets: i64::try_from(staged.snippets).unwrap_or(i64::MAX),
            total_tokens: i64::try_from(staged.tokens).unwrap_or(i64::MAX),
            indexed_at: laravel::now(),
        })
        .await?;
        let mut library = Library::find_or_fail(version.library_id).await?;
        update!(library {
            state: LibraryState::Active,
            last_indexed_at: laravel::now()
        })
        .await?;

        // Snippets cascade with their documents.
        Document::query()
            .filter(Document::library_version_id.eq(version_id) & Document::generation.ne(staged.generation))
            .delete()
            .await?;

        let runs =
            IndexRun::query().filter(IndexRun::library_version_id.eq(version_id) & IndexRun::finished_at.is_null());
        update!(runs {
            stage: "finalized",
            stats: serde_json::to_value(staged)?,
            finished_at: laravel::now(),
        })
        .await?;
        Ok(())
    })
    .await
}

/// Marks the version's last run failed. The served generation, if any, keeps serving.
pub async fn fail(version_id: u64, message: &str) -> laravel::Result<()> {
    let Some(mut version) = LibraryVersion::find(version_id).await? else {
        return Ok(());
    };
    update!(version {
        state: VersionState::Error,
        error: message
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

fn embedding_text(snippet: &Snippet) -> String {
    let text = format!("{}\n{}\n{}", snippet.title, snippet.description, snippet.content);
    text.chars().take(MAX_EMBED_CHARS).collect()
}

/// The README's first prose paragraph, skipping badges, images, HTML, lists, tables and quotes.
fn readme_summary(path: &Path) -> Option<String> {
    let max_file_bytes = Ingest::current().max_file_bytes;
    let text = files::read_bounded(path, max_file_bytes).ok()?;
    let doc = parse_markdown(&String::from_utf8_lossy(&text), &ParseOptions::default());
    let paragraph = doc
        .snippets
        .iter()
        .filter(|snippet| snippet.kind == SnippetKind::Info)
        .flat_map(|snippet| snippet.content.split("\n\n"))
        .map(str::trim)
        .find(|block| {
            let badge = block.starts_with("[![") || block.starts_with("![");
            !block.is_empty() && !badge && !block.starts_with(['<', '|', '>', '*', '-', '+'])
        })?;
    Some(
        paragraph
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(300)
            .collect(),
    )
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
