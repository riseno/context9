mod support;

use app::catalogue::counters;
use app::feeds::heads::{self, ScanRun};
use app::ingest::git;
use app::models::{Library, LibraryState, LibraryVersion, Takedown, VersionState};
use app::observability::ops;
use laravel::db;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Value, json};
use support::git::{Repo, rev_parse};
use support::logs::Logs;

const INDEXED: &str = "1111111111111111111111111111111111111111";
const HEAD: &str = "2222222222222222222222222222222222222222";

/// Runs stay queued, so that nothing is indexed.
fn with_token() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("GITHUB_TOKEN", "t")
        .create()
}

fn without_token() -> Application {
    app::testing::configure().with_env("GITHUB_TOKEN", "").create()
}

/// A finalized default version indexed at [`INDEXED`].
async fn indexed(name: &str, docs_oid: Option<&str>) -> laravel::Result<LibraryVersion> {
    let library = create!(Library::factory() {
        slug: format!("/acme/{name}"),
        repo_url: format!("https://github.com/acme/{name}"),
        state: LibraryState::Active,
    })
    .await?;
    let mut version = create!(LibraryVersion::factory() { library: &library }).await?;
    update!(version {
        state: VersionState::Finalized,
        commit_sha: Some(INDEXED.to_owned()),
        docs_oid: docs_oid.map(str::to_owned)
    })
    .await?;
    Ok(version)
}

async fn fresh(version: &LibraryVersion) -> laravel::Result<LibraryVersion> {
    LibraryVersion::find_or_fail(version.id).await
}

/// A root tree with a docs directory, as GraphQL lists one.
fn tree(docs: &str, src: &str) -> Value {
    json!({ "oid": format!("root-{docs}-{src}"), "entries": [
        { "name": "docs", "type": "tree", "oid": docs },
        { "name": "src", "type": "tree", "oid": src },
    ] })
}

fn digest(docs: &str) -> String {
    git::docs_digest("unused", [("docs", "tree", docs)])
}

fn repository(head: &str, tree: Value) -> Value {
    json!({ "defaultBranchRef": { "target": { "oid": head, "tree": tree } } })
}

fn answering(body: Value) -> HttpFake {
    client::fake().with("api.github.com/graphql", move |_: &Request| body.clone())
}

/// Answers a batch holding one repository.
fn answering_one(repository: Value) -> HttpFake {
    answering(json!({ "data": { "r0": repository } }))
}

fn query(request: &Request) -> String {
    request.data()["query"].as_str().unwrap_or_default().to_owned()
}

async fn counted(name: &str) -> laravel::Result<u64> {
    Ok(counters::day(laravel::time::today())
        .await?
        .get(name)
        .copied()
        .unwrap_or(0))
}

fn scanned(libraries: u64, calls: u64, moved: u64, started: u64) -> ScanRun {
    ScanRun {
        libraries,
        calls,
        moved,
        started,
    }
}

#[laravel::test(app = with_token)]
async fn a_batch_of_120_libraries_makes_3_calls(_app: Application) -> laravel::Result<()> {
    for number in 0..120 {
        indexed(&format!("lib{number}"), Some("aaa")).await?;
    }
    let http = answering(json!({ "data": {} }));

    let run = heads::scan(1000, false).await?;

    assert_eq!(run, scanned(120, 3, 0, 0));
    assert_eq!(counted("github_graphql").await?, 3);
    http.assert_sent_count(3);
    http.assert_sent(|request| {
        request.has_header("authorization", "Bearer t") && query(request).contains("r49: repository(")
    });
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_head_move_outside_docs_starts_no_run_and_keeps_commit_sha(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", Some(&digest("d1"))).await?;
    let _http = answering_one(repository(HEAD, tree("d1", "s2")));

    let run = heads::scan(10, false).await?;

    assert_eq!(run, scanned(1, 1, 0, 0));
    let after = fresh(&version).await?;
    assert_eq!(after.commit_sha.as_deref(), Some(INDEXED));
    assert_eq!(after.docs_oid, Some(digest("d1")));
    assert!(after.scanned_at.is_some());
    assert_eq!(counted("refresh_run").await?, 0);
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_docs_tree_change_starts_one_run_and_a_replay_starts_none(_app: Application) -> laravel::Result<()> {
    let mut version = indexed("demo", Some(&digest("d1"))).await?;
    let _http = answering_one(repository(HEAD, tree("d2", "s1")));

    assert_eq!(heads::scan(10, false).await?, scanned(1, 1, 1, 1));
    assert!(fresh(&version).await?.checked_at.is_some());
    assert_eq!(heads::scan(10, false).await?, scanned(0, 0, 0, 0));
    // Even when scanned again, the live run is not started twice.
    version = fresh(&version).await?;
    update!(version {
        scanned_at: None::<Timestamp>
    })
    .await?;
    assert_eq!(heads::scan(10, false).await?, scanned(1, 1, 1, 0));

    assert_eq!(counted("refresh_run").await?, 1);
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_missing_docs_oid_is_stored_when_the_head_is_the_indexed_commit(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", None).await?;
    let _http = answering_one(repository(INDEXED, tree("d1", "s1")));

    assert_eq!(heads::scan(10, false).await?, scanned(1, 1, 0, 0));

    assert_eq!(fresh(&version).await?.docs_oid, Some(digest("d1")));
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_missing_docs_oid_is_compared_with_the_indexed_commit(_app: Application) -> laravel::Result<()> {
    let same = indexed("same", None).await?;
    let changed = indexed("changed", None).await?;
    let gone = indexed("gone", None).await?;
    let mut code_only = repository(HEAD, tree("d1", "s2"));
    code_only["baseline"] = json!({ "tree": tree("d1", "s1") });
    let mut docs = repository(HEAD, tree("d2", "s1"));
    docs["baseline"] = json!({ "tree": tree("d1", "s1") });
    let mut rewritten = repository(HEAD, tree("d1", "s1"));
    rewritten["baseline"] = Value::Null;
    let http = answering(json!({ "data": { "r0": code_only, "r1": docs, "r2": rewritten } }));

    assert_eq!(heads::scan(10, false).await?, scanned(3, 1, 2, 2));

    http.assert_sent(|request| query(request).contains(&format!("baseline: object(oid: \"{INDEXED}\")")));
    assert_eq!(fresh(&same).await?.docs_oid, Some(digest("d1")));
    assert_eq!(fresh(&changed).await?.docs_oid, None);
    assert_eq!(fresh(&gone).await?.docs_oid, None);
    assert_eq!(counted("refresh_run").await?, 2);
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_docs_folder_is_compared_by_its_tree_id(_app: Application) -> laravel::Result<()> {
    let mut same = indexed("same", Some("t1")).await?;
    let mut unknown = indexed("unknown", None).await?;
    for version in [&mut same, &mut unknown] {
        update!(version {
            docs_folder: Some("a \"b\"".to_owned())
        })
        .await?;
    }
    let mut first = repository(HEAD, Value::Null);
    first["docs"] = json!({ "oid": "t1" });
    let mut second = repository(HEAD, Value::Null);
    second["docs"] = json!({ "oid": "t2" });
    second["baseline"] = json!({ "oid": "t2" });
    let http = answering(json!({ "data": { "r0": first, "r1": second } }));

    assert_eq!(heads::scan(10, false).await?, scanned(2, 1, 0, 0));

    http.assert_sent(|request| {
        let query = query(request);
        query.contains(r#"docs: object(expression: "HEAD:a \"b\"")"#)
            && query.contains(&format!(r#"baseline: object(expression: "{INDEXED}:a \"b\"")"#))
            && !query.contains("entries")
    });
    assert_eq!(fresh(&unknown).await?.docs_oid.as_deref(), Some("t2"));
    Ok(())
}

/// `git ls-tree` entries as GraphQL lists them: the pipeline and the scan must digest them alike.
#[laravel::test(app = with_token)]
async fn graphql_entries_digest_as_the_checkout_does(_app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[
        ("README.md", "# Demo"),
        ("docs/a.md", "# A"),
        ("context9.json", "{}"),
        ("src/lib.rs", "pub fn one() {}"),
    ]);
    let checkout = git::clone_shallow(&repo.url(), None).await?;
    let served = git::docs_oid(&checkout.dir, None).await?;
    let entries: Vec<Value> = [
        ("README.md", "blob"),
        ("context9.json", "blob"),
        ("docs", "tree"),
        ("src", "tree"),
    ]
    .iter()
    .map(|(name, kind)| json!({ "name": name, "type": kind, "oid": rev_parse(&repo.path, &format!("HEAD:{name}")) }))
    .collect();
    let version = indexed("demo", Some(&served)).await?;
    let root = rev_parse(&repo.path, "HEAD^{tree}");
    let _http = answering_one(repository(HEAD, json!({ "oid": root, "entries": entries })));

    assert_eq!(heads::scan(10, false).await?, scanned(1, 1, 0, 0));
    assert_eq!(fresh(&version).await?.docs_oid, Some(served));
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_not_found_repository_is_left_alone(_app: Application) -> laravel::Result<()> {
    let gone = indexed("gone", Some(&digest("d1"))).await?;
    let here = indexed("here", None).await?;
    let failed = indexed("failed", Some(&digest("d1"))).await?;
    let _http = answering(json!({
        "data": { "r0": null, "r1": repository(INDEXED, tree("d1", "s1")), "r2": repository(HEAD, Value::Null) },
        "errors": [
            { "type": "NOT_FOUND", "path": ["r0"], "message": "Could not resolve to a Repository" },
            { "path": ["r2", "defaultBranchRef", "target", "tree"], "message": "timeout" },
        ],
    }));

    assert_eq!(heads::scan(10, false).await?, scanned(3, 1, 0, 0));

    for version in [&gone, &failed] {
        let after = fresh(version).await?;
        assert_eq!(after.commit_sha.as_deref(), Some(INDEXED));
        assert_eq!(after.docs_oid, Some(digest("d1")));
        // Marked, so that it does not stay at the head of the queue.
        assert!(after.scanned_at.is_some());
    }
    assert_eq!(fresh(&here).await?.docs_oid, Some(digest("d1")));
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_refused_call_marks_nothing(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", Some("aaa")).await?;
    for number in 0..50 {
        indexed(&format!("lib{number}"), Some("aaa")).await?;
    }
    let http = answering(json!({ "errors": [{ "type": "RATE_LIMITED", "message": "slow down" }] }));

    assert_eq!(heads::scan(100, false).await?, scanned(0, 1, 0, 0));

    http.assert_sent_count(1);
    assert_eq!(fresh(&version).await?.scanned_at, None);
    Ok(())
}

#[laravel::test(app = with_token)]
async fn only_due_github_default_branches_no_takedown_covers_are_scanned(_app: Application) -> laravel::Result<()> {
    let hours_ago = |hours: i64| Some(laravel::now().minus(hours.hours()).timestamp());
    let due = indexed("due", Some("aaa")).await?;
    let mut recent = indexed("recent", Some("aaa")).await?;
    update!(recent {
        scanned_at: hours_ago(19)
    })
    .await?;
    let mut backing_off = indexed("failing", Some("aaa")).await?;
    update!(backing_off {
        scanned_at: hours_ago(21),
        check_failures: 1
    })
    .await?;
    let mut pinned = indexed("pinned", Some("aaa")).await?;
    update!(pinned {
        git_ref: Some("v1".to_owned())
    })
    .await?;
    let mut elsewhere = Library::find_or_fail(indexed("elsewhere", Some("aaa")).await?.library_id).await?;
    update!(elsewhere {
        repo_url: "https://gitlab.com/acme/elsewhere"
    })
    .await?;
    indexed("taken", Some("aaa")).await?;
    create!(Takedown {
        slug: "/acme/taken",
        repo_url: "https://github.com/acme/taken",
        reason: "asked",
        requested_by: "an issue",
        operator_id: None,
    })
    .await?;
    let mut older = indexed("older", Some("aaa")).await?;
    update!(older {
        scanned_at: hours_ago(21)
    })
    .await?;
    let http = answering(json!({ "data": {} }));

    // Never scanned first, then the oldest scan, up to the limit.
    assert_eq!(heads::scan(1, false).await?.libraries, 1);
    assert!(fresh(&due).await?.scanned_at.is_some());
    assert_eq!(heads::scan(10, false).await?.libraries, 1);
    http.assert_sent(|request| query(request).contains(r#"name: "older""#));
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_dry_run_counts_and_writes_nothing(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", Some(&digest("d1"))).await?;
    let _http = answering_one(repository(HEAD, tree("d2", "s1")));

    assert_eq!(heads::scan(10, true).await?, scanned(1, 1, 1, 0));

    assert_eq!(fresh(&version).await?.scanned_at, None);
    assert_eq!(counted("refresh_run").await?, 0);
    Ok(())
}

#[laravel::test(app = without_token)]
async fn without_a_token_it_does_nothing_and_says_so(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", Some("aaa")).await?;
    let http = client::fake();
    let logs = Logs::default();
    let _capture = tracing::subscriber::set_default(logs.clone());

    assert_eq!(heads::scan(10, false).await?, ScanRun::default());

    http.assert_nothing_sent();
    assert_eq!(fresh(&version).await?.scanned_at, None);
    assert!(logs.text().contains("GITHUB_TOKEN"), "{}", logs.text());
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_403_or_429_ends_the_scan(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", Some("aaa")).await?;
    for number in 0..50 {
        indexed(&format!("lib{number}"), Some("aaa")).await?;
    }
    for status in [403, 429] {
        let http = client::fake().with("api.github.com/graphql", status);
        assert_eq!(heads::scan(100, false).await?, scanned(0, 1, 0, 0));
        http.assert_sent_count(1);
    }
    assert_eq!(fresh(&version).await?.scanned_at, None);
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_failing_repository_fails_only_itself(_app: Application) -> laravel::Result<()> {
    let bad = indexed("bad", Some("aaa")).await?;
    let mut good = Vec::new();
    for number in 0..50 {
        good.push(indexed(&format!("lib{number}"), Some("aaa")).await?);
    }
    let _http = client::fake().with("api.github.com/graphql", |request: &Request| {
        match query(request).contains("name: \"bad\"") {
            true => client::response().status(502),
            false => client::response().body(r#"{ "data": {} }"#),
        }
    });

    assert_eq!(heads::scan(100, false).await?.libraries, 51);

    assert_eq!(fresh(&bad).await?.scanned_at, None);
    for version in &good {
        assert!(fresh(version).await?.scanned_at.is_some());
    }
    Ok(())
}

#[laravel::test(app = with_token)]
async fn an_outage_stamps_nothing(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", Some("aaa")).await?;
    for number in 0..50 {
        indexed(&format!("lib{number}"), Some("aaa")).await?;
    }
    let http = client::fake().with("api.github.com/graphql", 502);

    assert_eq!(heads::scan(100, false).await?.libraries, 51);

    // Given up on after ten failures in a row, not one call a repository.
    http.assert_sent_count(10);
    assert_eq!(fresh(&version).await?.scanned_at, None);
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_version_deleted_during_the_scan_does_not_end_it(_app: Application) -> laravel::Result<()> {
    let mut versions = Vec::new();
    for number in 0..52 {
        versions.push(indexed(&format!("lib{number}"), Some("aaa")).await?);
    }
    // Deleted as the first call is counted: after `due`, before the second batch is loaded.
    db::query!(
        "CREATE FUNCTION doom() RETURNS trigger LANGUAGE plpgsql AS
         'BEGIN DELETE FROM library_versions WHERE id = (SELECT max(id) - 1 FROM library_versions); RETURN NEW; END'"
    )
    .statement()
    .await?;
    db::query!("CREATE TRIGGER doom AFTER INSERT ON catalogue_counters FOR EACH ROW EXECUTE FUNCTION doom()")
        .statement()
        .await?;
    let _http = answering(json!({ "data": {} }));

    heads::scan(100, false).await?;

    assert!(fresh(&versions[51]).await?.scanned_at.is_some());
    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_batch_with_nothing_to_ask_is_marked_without_a_call(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", Some("aaa")).await?;
    let mut library = Library::find_or_fail(version.library_id).await?;
    update!(library {
        repo_url: "https://github.com/acme/demo/tree/main"
    })
    .await?;
    let http = client::fake();

    assert_eq!(heads::scan(10, false).await?, scanned(1, 0, 0, 0));

    http.assert_nothing_sent();
    assert!(fresh(&version).await?.scanned_at.is_some());
    Ok(())
}

/// A root tree without a documentation directory, whose digest is the tree's own id.
fn undocumented(root: &str) -> Value {
    json!({ "oid": root, "entries": [{ "name": "src", "type": "tree", "oid": root }] })
}

async fn checked_hours_ago(version: &LibraryVersion, hours: i64) -> laravel::Result<()> {
    let mut version = fresh(version).await?;
    update!(version {
        checked_at: Some(laravel::now().minus(hours.hours()).timestamp()),
        scanned_at: None::<Timestamp>
    })
    .await?;
    Ok(())
}

#[laravel::test(app = with_token)]
async fn without_a_docs_directory_a_run_waits_for_the_tier_interval(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", Some("root1")).await?;
    checked_hours_ago(&version, 167).await?;
    let _http = answering_one(repository(HEAD, undocumented("root2")));

    assert_eq!(heads::scan(10, false).await?, scanned(1, 1, 1, 0));
    let waiting = fresh(&version).await?;
    assert_eq!(waiting.docs_oid.as_deref(), Some("root1"));
    assert!(waiting.scanned_at.is_some());
    assert_eq!(counted("refresh_run").await?, 0);

    checked_hours_ago(&version, 168).await?;
    assert_eq!(heads::scan(10, false).await?, scanned(1, 1, 1, 1));
    let started = fresh(&version).await?.checked_at.expect("checked");
    assert!(started > laravel::now().minus(1.hours()).timestamp());
    Ok(())
}

#[laravel::test(app = with_token)]
async fn without_a_docs_directory_a_queried_library_is_due_sooner(_app: Application) -> laravel::Result<()> {
    let version = indexed("demo", None).await?;
    checked_hours_ago(&version, 7).await?;
    let mut answer = repository(HEAD, undocumented("root2"));
    answer["baseline"] = json!({ "tree": undocumented("root1") });
    let _http = answering_one(answer);

    assert_eq!(heads::scan(10, false).await?, scanned(1, 1, 1, 0));
    assert_eq!(fresh(&version).await?.docs_oid, None);

    let (id, today) = (version.library_id, laravel::time::today());
    db::query!("INSERT INTO query_stats (library_id, day, queries) VALUES ({id}, {today}, 100)")
        .insert()
        .await?;
    checked_hours_ago(&version, 7).await?;
    assert_eq!(heads::scan(10, false).await?, scanned(1, 1, 1, 1));
    Ok(())
}

#[laravel::test(app = with_token)]
async fn graphql_points_do_not_overwrite_the_rest_figure(_app: Application) -> laravel::Result<()> {
    indexed("demo", Some("aaa")).await?;
    let _http = client::fake().with("api.github.com/graphql", |_: &Request| {
        client::response()
            .header("x-ratelimit-remaining", "12")
            .body(r#"{ "data": {} }"#)
    });
    ops::note_github_remaining(4000, None).await;

    heads::scan(10, false).await?;

    assert_eq!(ops::snapshot().await?.github_remaining, Some(4000));
    Ok(())
}
