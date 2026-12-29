use context9_core::reputation;
use laravel::head::{self, Head};
use laravel::http::client::reqwest::Url;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use super::PRIVATE_NO_CACHE;
use crate::models::LibraryState;
use crate::ondemand::status::{self, Status};
use crate::retrieval::{self, LibraryPage, Listing};

/// As long as the search field takes.
const MAX_QUERY_CHARS: usize = 200;
/// One page of results, and no further pages.
const MAX_RESULTS: i64 = 50;

#[laravel::query]
pub struct SearchParams {
    q: Option<String>,
}

/// `GET /libraries?q=`: the served libraries `resolve-library-id` lists for `q`, in its order. It
/// only reads: a library nobody has indexed is never looked up from the website.
pub async fn index(Query(params): Query<SearchParams>) -> laravel::Result<Page> {
    let q: String = params
        .q
        .unwrap_or_default()
        .trim()
        .chars()
        .take(MAX_QUERY_CHARS)
        .collect();
    let found = match q.is_empty() {
        true => Vec::new(),
        false => retrieval::resolve_libraries(&q, "", MAX_RESULTS).await?,
    };
    let results: Vec<Value> = found
        .iter()
        .map(|result| {
            json!({
                "id": result.id,
                "title": result.title,
                "description": result.description,
                "snippets": result.total_snippets,
                "trust": result.trust_score,
                "reputation": reputation(result.trust_score),
                "lastIndexedAt": result.last_update_date,
                // `resolve_libraries` lists only served libraries.
                "status": "ready",
            })
        })
        .collect();
    Ok(inertia::render("Libraries/Index", props! { q, results }).with_header("cache-control", PRIVATE_NO_CACHE))
}

/// `GET /libraries/{*slug}`: what the library is, its versions and its default version's last run.
/// A disallowed one, a takedown among them, is a 404 that says why and shows nothing of it; one
/// its owner moved answers where it went. No shared cache keeps any of these, though the session
/// cookie also keeps one out: a path ending in `.js` is a static asset to the hosting edge.
pub async fn show(Params(slug): Params<String>) -> laravel::Result<Response> {
    let slug = format!("/{}", slug.to_lowercase());
    let page = retrieval::library_page(&slug)
        .await?
        .ok_or_else(|| laravel::abort(404).with_header("cache-control", PRIVATE_NO_CACHE))?;
    let page = match page {
        LibraryPage::Withdrawn { reason } => {
            head::merge(Head::new().title("Not Found"));
            let error = json!({ "status": 404, "message": "Not Found" });
            inertia::render("Error", props! { error, reason }).with_status(404)
        }
        LibraryPage::Listed(listing) => {
            let Listing {
                library,
                status,
                versions,
                run,
            } = *listing;
            if let (LibraryState::Redirect, Some(target)) = (library.state, &library.redirect_to) {
                return Ok(Redirect::to(format!("/libraries{target}"))
                    .permanent()
                    .into_response()
                    .with_header("cache-control", PRIVATE_NO_CACHE));
            }
            let mut head = Head::new().title(&library.title);
            if !library.description.is_empty() {
                head = head.description(&library.description);
            }
            head::merge(head);
            let versions: Vec<Value> = versions
                .iter()
                .map(|version| {
                    json!({
                        "name": version.label,
                        "isDefault": version.is_default,
                        "snippets": version.total_snippets,
                        "state": version.state,
                        "lastIndexedAt": version.indexed_at,
                        "generation": version.generation,
                    })
                })
                .collect();
            let run = run.map(|run| {
                json!({
                    "state": run.stage,
                    "lastError": run.error.map(|error| status::reason(Some(&error))),
                    "startedAt": run.started_at,
                })
            });
            let library = json!({
                "id": library.slug,
                "title": library.title,
                "description": library.description,
                "repoUrl": public_url(&library.repo_url),
                "license": library.license,
                "stars": library.stars,
                "trust": library.trust_score,
                "reputation": reputation(library.trust_score),
                "state": state(&status),
            });
            let help = json!({ "contextJson": "https://github.com/riseno/context9#context9json" });
            inertia::render("Libraries/Show", props! { library, versions, run, help })
        }
    };
    Ok(page.with_header("cache-control", PRIVATE_NO_CACHE).into_response())
}

/// The status as the page's pill names it; a retry that is due has still failed.
fn state(status: &Status) -> &'static str {
    match status {
        Status::Ready => "ready",
        Status::Pending { .. } => "pending",
        Status::Failed { .. } | Status::RetryDue => "failed",
        Status::Rejected { .. } => "rejected",
    }
}

/// An https URL without the user or password an operator's URL may hold; `None` for anything else,
/// such as a local repository's path.
fn public_url(url: &str) -> Option<String> {
    let mut url = Url::parse(url).ok().filter(|url| url.scheme() == "https")?;
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    Some(url.into())
}
