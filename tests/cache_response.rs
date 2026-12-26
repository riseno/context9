mod support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use app::models::{Document, Library, LibraryVersion, Snippet, SnippetKind, User, VersionState};
use app::observability::metrics::CACHE_HIT;
use app::retrieval::cache::{self, Cached};
use app::submissions::review;
use app::workflows::IndexLibraryVersion;
use laravel::db::{self, Vector, col};
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::workflow;
use serde_json::json;
use support::git::Repo;
use support::{MIT, fake_embeddings, seed_demo, seed_library};

const CONTEXT: &str = "/api/v2/context?libraryId=/acme/demo&query=routing";
const SEARCH: &str = "/api/v2/libs/search?libraryName=demo&query=routing";
const PRIVATE_SHORT: &str = "private, max-age=300";

/// The store production runs on, the database's, with a slot for every key, so no two answers of
/// a test share one. Query vectors are not reused, so the embedding calls count the misses.
fn database_store() -> ApplicationBuilder {
    app::testing::configure().with_envs([
        ("CACHE_STORE", "database"),
        ("CACHE_RESPONSE_MAX_ENTRIES", "1099511627776"),
        ("EMBEDDINGS_QUERY_CACHE_SECONDS", "0"),
        ("LIMIT_ANON_PER_MINUTE", "1000"),
    ])
}

fn cached() -> Application {
    database_store().create()
}

/// The database store at the default cap.
fn default_cap() -> Application {
    app::testing::configure().with_env("CACHE_STORE", "database").create()
}

/// On-demand on, with at most two lookups pending and one an hour per network.
fn on_demand() -> Application {
    database_store()
        .with_envs([
            ("ONDEMAND_ENABLED", "true"),
            ("ONDEMAND_MAX_PENDING", "2"),
            ("ONDEMAND_PER_IP_PER_HOUR", "1"),
        ])
        .create()
}

/// Embeddings, and GitHub saying every `/acme` repository is MIT.
fn github() -> HttpFake {
    fake_embeddings().with(
        "api.github.com/repos/acme/*",
        json!({ "stargazers_count": 500, "license": { "spdx_id": "MIT" } }),
    )
}

/// The answers in the cache table, but for degraded ones, which have slots of their own.
async fn stored() -> laravel::Result<u64> {
    db::table("cache")
        .filter(col("key").contains("response:"))
        .count()
        .await
}

fn context(library_id: &str) -> String {
    format!("/api/v2/context?libraryId={library_id}&query=routing")
}

/// The text `query-docs` answers for `library_id` and `query`.
async fn query_docs(app: &Application, library_id: &str, query: &str) -> String {
    let response = app
        .post("/mcp")
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "query-docs", "arguments": { "libraryId": library_id, "query": query } },
        }))
        .await;
    response.assert_ok();
    let result = &response.json()["result"];
    assert_eq!(result["isError"], false, "{result}");
    result["content"][0]["text"].as_str().expect("text").to_owned()
}

/// Today's served queries of `slug`.
async fn queries(slug: &str) -> laravel::Result<i64> {
    let count =
        db::query!("SELECT q.queries FROM query_stats q JOIN libraries l ON l.id = q.library_id WHERE l.slug = {slug}")
            .scalar::<i64>()
            .await?;
    Ok(count.unwrap_or(0))
}

/// A finalized version `label` of `/acme/demo` besides its default, serving one snippet.
async fn add_version(label: &str) -> laravel::Result<()> {
    let library = Library::first_where(Library::slug.eq("/acme/demo"))
        .await?
        .expect("the demo");
    let version = create!(LibraryVersion::factory() {
        library: &library,
        label,
        is_default: false,
        state: VersionState::Finalized,
        generation: 1,
    })
    .await?;
    let document =
        create!(Document::factory() { library_version: &version, generation: 1, path: "docs/routing.md" }).await?;
    create!(Snippet::factory() {
        library_version: &version,
        document: &document,
        generation: 1,
        kind: SnippetKind::Info,
        title: "Routing",
        content: format!("Routing in {label}."),
        embedding: Vector::from(vec![0.1; 768]),
    })
    .await?;
    Ok(())
}

/// A 202 (a lookup on its way), a 429 (the network's lookup quota spent), a 503 (the pending cap
/// reached) and a 404 (a served library no snippet of answers), in that order.
async fn every_unavailable(app: &Application) -> laravel::Result<Vec<TestResponse>> {
    seed_demo().await?;
    let widget = app.get(context("/acme/widget")).with_ip([198, 51, 100, 1]).await;
    widget.assert_status(202);
    let quota = app.get(context("/acme/gadget")).with_ip([198, 51, 100, 1]).await;
    quota.assert_too_many_requests();
    app.get(context("/acme/gadget"))
        .with_ip([198, 51, 100, 2])
        .await
        .assert_status(202);
    let busy = app.get(context("/acme/gizmo")).with_ip([198, 51, 100, 3]).await;
    busy.assert_status(503);
    db::query!("DELETE FROM snippets").statement().await?;
    let unmatched = app.get(CONTEXT).await;
    unmatched.assert_not_found();
    Ok(vec![widget, quota, busy, unmatched])
}

#[laravel::test(app = cached)]
async fn the_second_identical_query_is_a_hit_and_embeds_nothing(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    let hits = CACHE_HIT.load(Ordering::Relaxed);

    let first = app.get(CONTEXT).await;
    first.assert_ok();
    for _ in 0..99 {
        let response = app.get(CONTEXT).await;
        response
            .assert_ok()
            .assert_header("etag", first.header("etag").unwrap());
        assert_eq!(response.text(), first.text());
    }

    http.assert_sent_count(1);
    assert!(CACHE_HIT.load(Ordering::Relaxed) - hits >= 99);
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_reindex_changes_the_key(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    app.get(CONTEXT).await.assert_ok();

    // What a finished run leaves: the next generation served, its text new.
    db::query!("UPDATE library_versions SET generation = 2")
        .update()
        .await?;
    db::query!("UPDATE documents SET generation = 2").update().await?;
    db::query!("UPDATE snippets SET generation = 2, description = 'Routes are new in generation two.'")
        .update()
        .await?;
    let response = app.get(CONTEXT).await;

    response.assert_ok().assert_see("Routes are new in generation two.");
    http.assert_sent_count(2);
    Ok(())
}

#[laravel::test(app = cached)]
async fn an_answer_ranked_without_its_query_vector_is_not_kept(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let down = client::fake().with("*/embeddings", 503);
    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_see("### Routing")
        .assert_header_missing("cache-control");
    drop(down);
    assert_eq!(stored().await?, 0);

    let http = fake_embeddings();
    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_header("cache-control", PRIVATE_SHORT);
    app.get(CONTEXT).await.assert_ok();
    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_new_index_of_the_same_generation_changes_the_key(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    app.get(CONTEXT).await.assert_ok();

    // A library withdrawn and allowed again serves generation 1 again, indexed anew.
    db::query!("UPDATE library_versions SET indexed_at = indexed_at + interval '1 hour'")
        .update()
        .await?;
    db::query!("UPDATE snippets SET description = 'Indexed again.'")
        .update()
        .await?;

    app.get(CONTEXT).await.assert_ok().assert_see("Indexed again.");
    http.assert_sent_count(2);
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_hit_still_counts_as_a_query_of_the_library(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;

    app.get(CONTEXT).await.assert_ok();
    app.get(CONTEXT).await.assert_ok();
    query_docs(&app, "/acme/demo", "routing").await;

    http.assert_sent_count(1);
    assert_eq!(queries("/acme/demo").await?, 3);
    Ok(())
}

#[laravel::test(app = cached)]
async fn query_docs_and_the_text_answer_share_entries(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;

    let first = query_docs(&app, "/acme/demo", "routing").await;
    assert_eq!(query_docs(&app, "/acme/demo", "routing").await, first);
    http.assert_sent_count(1);

    let text = app.get("/api/v2/context?libraryId=/acme/demo&query=middleware").await;
    text.assert_ok();
    assert_eq!(query_docs(&app, "/acme/demo", "middleware").await, text.text());
    http.assert_sent_count(2);
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_disallowed_or_taken_down_library_is_never_served_from_cache(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let operator = create!(User::factory() { github_id: 4242 }).await?;
    seed_library("/acme/demo").await?;
    seed_library("/acme/gadget").await?;
    for library_id in ["/acme/demo", "/acme/gadget"] {
        app.get(context(library_id)).await.assert_ok();
        app.get(context(library_id)).await.assert_ok();
    }
    assert_eq!(stored().await?, 2);

    review::takedown(&operator, "/acme/demo", "the owner asked", "a report").await?;
    review::disallow(&operator, "/acme/gadget", "not documentation").await?;

    for library_id in ["/acme/demo", "/acme/gadget"] {
        app.get(context(library_id)).await.assert_not_found();
    }
    Ok(())
}

#[laravel::test(app = on_demand)]
async fn a_202_429_503_or_404_is_never_stored(app: Application) -> laravel::Result<()> {
    let _http = github();
    let _workflows = workflow::fake();

    every_unavailable(&app).await?;

    assert_eq!(stored().await?, 0);
    Ok(())
}

#[laravel::test(app = on_demand)]
async fn an_on_demand_lookup_is_never_cached(app: Application) -> laravel::Result<()> {
    let _http = github();
    let workflows = workflow::fake();
    app.get(context("/acme/widget")).await.assert_status(202);
    assert!(
        query_docs(&app, "/acme/widget", "routing")
            .await
            .contains("is being indexed")
    );
    drop(workflows);
    assert_eq!(stored().await?, 0);

    let repo = Repo::new(&[
        (
            "docs/routing.md",
            "# Routing\n\nRouting maps a path to the widget's handler.\n",
        ),
        ("LICENSE", MIT),
    ]);
    let mut library = Library::first_where(Library::slug.eq("/acme/widget")).await?.unwrap();
    update!(library { repo_url: repo.url() }).await?;
    let version = library.versions().first_or_fail().await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    app.get(context("/acme/widget"))
        .await
        .assert_ok()
        .assert_see("Routing maps a path to the widget's handler.");
    assert_eq!(stored().await?, 1);
    Ok(())
}

#[laravel::test(app = cached)]
async fn if_none_match_answers_304_without_a_body(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    let first = app.get(CONTEXT).await;
    let etag = first.header("etag").expect("an ETag").to_owned();

    let response = app.get(CONTEXT).header("if-none-match", &etag).await;
    response
        .assert_status(304)
        .assert_header("etag", &etag)
        .assert_header("cache-control", PRIVATE_SHORT);
    assert!(response.bytes().is_empty());

    for held in [format!("W/{etag}"), format!("\"other\", {etag}")] {
        app.get(CONTEXT).header("if-none-match", &held).await.assert_status(304);
    }
    let changed = app.get(CONTEXT).header("if-none-match", "\"other\"").await;
    changed.assert_ok();
    assert_eq!(changed.text(), first.text());
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_different_language_or_version_or_type_is_a_different_key(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    add_version("2.0").await?;
    let asks = [
        CONTEXT.to_owned(),
        format!("{CONTEXT}&language=python"),
        format!("{CONTEXT}&type=json"),
        format!("{CONTEXT}&version=2.0"),
        format!("{CONTEXT}&version=9"),
    ];

    let mut bodies = Vec::new();
    for ask in &asks {
        let response = app.get(ask).await;
        response.assert_ok();
        bodies.push(response.text());
    }
    for ask in &asks {
        app.get(ask).await.assert_ok();
    }

    http.assert_sent_count(asks.len());
    assert!(bodies[3].contains("Routing in 2.0."), "{}", bodies[3]);
    assert!(bodies[4].contains("version 9 is not indexed"), "{}", bodies[4]);
    assert_ne!(bodies[0], bodies[2]);
    Ok(())
}

#[laravel::test(app = cached)]
async fn query_case_and_whitespace_share_a_key(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;

    for query in [
        "routing%20middleware",
        "Routing%20%20Middleware",
        "%20routing%09MIDDLEWARE%0A",
    ] {
        app.get(format!("/api/v2/context?libraryId=/acme/demo&query={query}"))
            .await
            .assert_ok();
    }

    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_hit_still_spends_the_throttle_token(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    app.freeze_time();

    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_header("x-ratelimit-remaining", "999");
    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_header("x-ratelimit-remaining", "998");

    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test(app = default_cap)]
async fn the_store_is_bounded(_app: Application) -> laravel::Result<()> {
    let answer = Cached::text("an answer".to_owned());
    let hour = Duration::from_secs(3600);

    for query in 0..=5000 {
        cache::store(&format!("ctx:/acme/demo:1:1:{query}"), &answer, hour).await;
    }

    assert!(stored().await? <= 5000);
    assert_eq!(cache::lookup("ctx:/acme/demo:1:1:5000").await?, Some(answer));
    Ok(())
}

#[laravel::test(app = on_demand)]
async fn cache_headers_are_private_and_short(app: Application) -> laravel::Result<()> {
    let _http = github();
    let _workflows = workflow::fake();
    seed_library("/acme/other").await?;

    app.get(context("/acme/other"))
        .await
        .assert_ok()
        .assert_header("cache-control", PRIVATE_SHORT)
        .assert_header_present("etag");
    for response in every_unavailable(&app).await? {
        response
            .assert_header_missing("cache-control")
            .assert_header_missing("etag");
    }
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_search_is_kept_until_a_library_changes(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let first = app.get(SEARCH).await;
    first.assert_ok().assert_header("cache-control", PRIVATE_SHORT);

    // Behind the cache's back: `updated_at` is left as it was.
    db::query!("UPDATE libraries SET title = 'Renamed'").update().await?;
    assert_eq!(app.get(SEARCH).await.text(), first.text());

    let operator = create!(User::factory() { github_id: 4242 }).await?;
    review::takedown(&operator, "/acme/demo", "the owner asked", "a report").await?;
    let response = app.get(SEARCH).await;
    response.assert_ok();
    assert_eq!(response.json()["results"], json!([]));
    Ok(())
}

#[laravel::test(app = cached)]
async fn different_budgets_are_different_cache_entries(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;

    // The default, by name or not, and two budgets of their own: three answers, each kept.
    for tokens in ["", "&tokens=5000", "&tokens=1000", "&tokens=12000", "&tokens=1000"] {
        app.get(format!("{CONTEXT}{tokens}")).await.assert_ok();
    }

    assert_eq!(stored().await?, 3);
    Ok(())
}
