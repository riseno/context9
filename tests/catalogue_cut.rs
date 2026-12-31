mod support;

use app::catalogue::packages;
use app::feeds::{self, heads};
use app::ingest::refresh;
use app::models::{Library, LibraryKind, LibraryState, LibraryVersion, VersionState};
use laravel::db;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::process::{self, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Value, json};
use support::docs_oid_of_tree;

const OLD: &str = "1111111111111111111111111111111111111111";
const NEW: &str = "2222222222222222222222222222222222222222";
const NET: i64 = 30 * 24;

/// Runs stay queued, so that nothing is indexed.
fn app_with(feeds: &str, token: &str) -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("CATALOGUE_FEEDS", feeds)
        .with_env("GITHUB_TOKEN", token)
        .create()
}

fn feeds_on() -> Application {
    app_with("true", "t")
}

fn feeds_off() -> Application {
    app_with("false", "t")
}

fn no_token() -> Application {
    app_with("true", "")
}

/// Every `ls-remote` answers [`OLD`], but [`NEW`] for the URLs `moved` picks.
fn remotes(moved: impl Fn(&str) -> bool + Send + Sync + 'static) -> ProcessFake {
    process::fake()
        .with("git *ls-remote*", move |git: &Invocation| {
            let url = git
                .arguments()
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .find(|argument| argument.starts_with("https://"))
                .expect("a remote");
            let sha = if moved(&url) { NEW } else { OLD };
            process::result().output(format!(
                "ref: refs/heads/main\tHEAD\n{sha}\tHEAD\n{sha}\trefs/heads/main\n"
            ))
        })
        .prevent_stray_processes()
}

/// A finalized version of an active library, indexed at [`OLD`] and checked `age` seconds ago.
struct Fixture {
    slug: String,
    repo_url: String,
    kind: LibraryKind,
    is_default: bool,
    git_ref: Option<&'static str>,
    package: Option<&'static str>,
    failures: i32,
    age: i64,
}

impl Fixture {
    fn new(name: &str, age_hours: i64) -> Fixture {
        Fixture {
            slug: format!("/acme/{name}"),
            repo_url: format!("https://github.com/acme/{name}"),
            kind: LibraryKind::Git,
            is_default: true,
            git_ref: None,
            package: None,
            failures: 0,
            age: age_hours * 3600,
        }
    }

    /// Hosted where the head scan does not look.
    fn on_gitea(mut self) -> Fixture {
        self.repo_url = self.repo_url.replace("github.com", "gitea.com");
        self
    }

    async fn create(&self) -> laravel::Result<(Library, LibraryVersion)> {
        let library = create!(Library::factory() {
            slug: self.slug.clone(),
            repo_url: self.repo_url.clone(),
            kind: self.kind,
            state: LibraryState::Active,
        })
        .await?;
        let mut version = create!(LibraryVersion::factory() { library: &library }).await?;
        let checked_at = laravel::now().timestamp().checked_sub(self.age.seconds()).unwrap();
        update!(version {
            label: if self.is_default {
                "latest".to_owned()
            } else {
                "v1".to_owned()
            },
            is_default: self.is_default,
            git_ref: self.git_ref.map(str::to_owned),
            state: VersionState::Finalized,
            generation: 1,
            commit_sha: Some(OLD.to_owned()),
            docs_oid: Some(docs_oid_of_tree("d1")),
            check_failures: self.failures,
            checked_at: Some(checked_at),
            scanned_at: Some(laravel::now().timestamp()),
            read_at: Some(laravel::now().timestamp())
        })
        .await?;
        if let Some(registry) = self.package {
            packages::record(library.id, registry, &self.slug[1..]).await?;
        }
        Ok((library, version))
    }
}

/// The slugs of the versions whose check is newer than the fixture made it.
async fn checked_since(since: Timestamp) -> laravel::Result<Vec<String>> {
    let rows = db::query!(
        "SELECT l.slug || ':' || v.label AS name FROM library_versions v JOIN libraries l ON l.id = v.library_id
         WHERE v.checked_at >= {since} ORDER BY l.slug"
    )
    .select()
    .await?;
    rows.iter().map(|row| row.try_get("name")).collect()
}

#[laravel::test(app = feeds_off)]
async fn feeds_off_changes_nothing(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _git = remotes(|_| false);
    // The tiers' hours, which hold with the feeds off: (queries, is_default, kind, failures, hours).
    let (git, site) = (LibraryKind::Git, LibraryKind::Website);
    let table = [
        (100, true, git, 0, 6),
        (10, true, git, 0, 24),
        (0, true, git, 0, 168),
        (100, false, git, 0, 168),
        (10, false, git, 0, 168),
        (0, false, git, 0, 168),
        (100, true, site, 0, 168),
        (0, false, site, 0, 168),
        (100, true, git, 3, 48),
        (10, true, git, 3, 192),
        (0, true, git, 3, 1344),
        (100, false, git, 3, 1344),
    ];
    let mut due = Vec::new();
    for (row, (queries, is_default, kind, failures, hours)) in table.into_iter().enumerate() {
        for (name, age) in [("due", hours), ("early", hours - 1)] {
            let (library, _) = Fixture {
                is_default,
                kind,
                failures,
                package: Some("npm"),
                ..Fixture::new(&format!("{name}{row:02}"), age)
            }
            .create()
            .await?;
            let (id, today) = (library.id, laravel::time::today());
            db::query!("INSERT INTO query_stats (library_id, day, queries) VALUES ({id}, {today}, {queries})")
                .insert()
                .await?;
            if name == "due" {
                due.push(format!(
                    "/acme/{name}{row:02}:{}",
                    if is_default { "latest" } else { "v1" }
                ));
            }
        }
    }

    refresh::run_due().await?;

    due.sort();
    assert_eq!(checked_since(laravel::now().timestamp()).await?, due);
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn covered_default_git_version_waits_the_safety_net(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _git = remotes(|_| false);
    feed_read("npm", 47, 0).await?;
    for (name, age) in [("early", NET - 1), ("due", NET)] {
        // By the head scan.
        Fixture::new(&format!("{name}-scanned"), age).create().await?;
        // By a registry's feed, a pinned ref included.
        Fixture {
            package: Some("npm"),
            git_ref: Some("main"),
            ..Fixture::new(&format!("{name}-fed"), age).on_gitea()
        }
        .create()
        .await?;
    }

    refresh::run_due().await?;

    assert_eq!(
        checked_since(laravel::now().timestamp()).await?,
        ["/acme/due-fed:latest", "/acme/due-scanned:latest"]
    );
    Ok(())
}

async fn feed_read(feed: &str, hours_ago: i64, failures: i32) -> laravel::Result<()> {
    let at = laravel::now().minus(hours_ago.hours()).timestamp();
    db::query!("INSERT INTO feed_cursors (feed, cursor, failures, updated_at) VALUES ({feed}, '1', {failures}, {at})")
        .insert()
        .await?;
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn without_evidence_of_a_watcher_a_version_keeps_its_tier(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _git = remotes(|_| false);
    feed_read("npm", 49, 0).await?;
    feed_read("pypi", 1, 1).await?;
    for (name, registry) in [("stale-feed", "npm"), ("failing-feed", "pypi"), ("never-read", "go")] {
        Fixture {
            package: Some(registry),
            ..Fixture::new(name, 168).on_gitea()
        }
        .create()
        .await?;
    }
    for (name, scanned) in [("stale-scan", Some(49)), ("never-scanned", None), ("scanned", Some(47))] {
        let (_, mut version) = Fixture::new(name, 168).create().await?;
        let scanned_at = scanned.map(|hours: i64| laravel::now().minus(hours.hours()).timestamp());
        update!(version { read_at: scanned_at }).await?;
    }
    // A healthy package feed says nothing of a version the head scan watches.
    feed_read("rubygems", 1, 0).await?;
    let (_, mut released) = Fixture {
        package: Some("rubygems"),
        ..Fixture::new("released", 168)
    }
    .create()
    .await?;
    update!(released {
        read_at: None::<Timestamp>
    })
    .await?;

    refresh::run_due().await?;

    assert_eq!(
        checked_since(laravel::now().timestamp()).await?,
        [
            "/acme/failing-feed:latest",
            "/acme/never-read:latest",
            "/acme/never-scanned:latest",
            "/acme/released:latest",
            "/acme/stale-feed:latest",
            "/acme/stale-scan:latest"
        ]
    );
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn a_repository_the_scan_could_not_read_is_not_watched(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _git = remotes(|_| false);
    let mut versions = Vec::new();
    // Read by the last scan, a day ago; the scan asks in this order.
    for name in ["errored", "missing", "read"] {
        let (_, mut version) = Fixture::new(name, 168).create().await?;
        let scanned_at = Some(laravel::now().minus(21.hours()).timestamp());
        update!(version { scanned_at: scanned_at }).await?;
        versions.push(version);
    }
    let head = json!({ "defaultBranchRef": { "target": { "oid": OLD, "tree": { "oid": "root", "entries": [] } } } });
    let _http = client::fake().with("api.github.com/graphql", move |_: &Request| {
        json!({
            "data": { "r0": head, "r1": null, "r2": head },
            "errors": [{ "path": ["r0"], "message": "timeout" }],
        })
    });

    assert_eq!(heads::scan(10, false).await?.libraries, 3);
    // Asked, so they wait their turn behind the others like any other.
    assert_eq!(heads::scan(10, false).await?.libraries, 0);
    refresh::run_due().await?;

    assert_eq!(
        checked_since(laravel::now().timestamp()).await?,
        ["/acme/errored:latest", "/acme/missing:latest"]
    );
    Ok(())
}

/// What neither a feed nor the head scan watches keeps its tier: cold here, so 168 hours.
fn unwatched(age: i64) -> Vec<Fixture> {
    vec![
        Fixture::new("gitea", age).on_gitea(),
        Fixture {
            package: Some("hex"),
            ..Fixture::new("no-such-feed", age).on_gitea()
        },
        Fixture {
            git_ref: Some("main"),
            ..Fixture::new("pinned", age)
        },
        Fixture {
            is_default: false,
            package: Some("npm"),
            ..Fixture::new("tag", age)
        },
        // A release the feed saw is not seen again, so a failure is retried by time.
        Fixture {
            package: Some("npm"),
            failures: 1,
            ..Fixture::new("failing", 2 * age)
        },
    ]
}

#[laravel::test(app = feeds_on)]
async fn uncovered_version_keeps_its_tier(app: Application) -> laravel::Result<()> {
    let _git = remotes(|_| false);
    app.freeze_second();
    for fixture in unwatched(168) {
        fixture.create().await?;
    }

    refresh::run_due().await?;

    assert_eq!(
        checked_since(laravel::now().timestamp()).await?,
        [
            "/acme/failing:latest",
            "/acme/gitea:latest",
            "/acme/no-such-feed:latest",
            "/acme/pinned:latest",
            "/acme/tag:v1"
        ]
    );
    Ok(())
}

#[laravel::test(app = no_token)]
async fn without_a_github_token_the_head_scan_covers_nothing(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _git = remotes(|_| false);
    Fixture::new("demo", 168).create().await?;

    assert_eq!(refresh::run_due().await?.checked, 1);
    Ok(())
}

const REGISTRIES: [&str; 7] = ["npm", "pypi", "go", "packagist", "rubygems", "crates", "maven"];
const LIBRARIES: usize = 1000;

fn registry(library: usize) -> &'static str {
    REGISTRIES[library % 7]
}

fn package(library: usize) -> String {
    match registry(library) {
        "go" => format!("github.com/acme/lib{library}"),
        "packagist" => format!("acme/lib{library}"),
        "maven" => format!("org.acme:lib{library}"),
        _ => format!("lib{library}"),
    }
}

/// 50 release in the day, spread over the tiers as the libraries are.
fn releases(library: usize) -> bool {
    library.is_multiple_of(20)
}

/// 20 of those change their docs.
fn changes_docs(library: usize) -> bool {
    releases(library) && (library / 20) % 5 < 2
}

/// 40 others commit to `src/` alone.
fn commits_code(library: usize) -> bool {
    library % 25 == 1
}

fn number(name: &str) -> usize {
    let digits = name.rsplit("lib").next().unwrap_or_default();
    digits
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// 100 hot, 300 warm and 600 cold libraries, each shipping one package, their last checks spread
/// evenly over the interval each waits, as a catalogue in its steady state has them.
async fn catalogue(feeds: bool) -> laravel::Result<()> {
    let today = laravel::time::today();
    for library in 0..LIBRARIES {
        let (queries, hours, position, of) = match library {
            0..100 => (100, 6, library, 100),
            100..400 => (10, 24, library - 100, 300),
            _ => (0, 168, library - 400, 600),
        };
        let age = match feeds {
            // Scattered, so that each tier spreads over the whole safety net.
            true => NET * 3600 * (2 * (library * 617 % LIBRARIES) as i64 + 1) / (2 * LIBRARIES as i64),
            false => hours * 3600 * (2 * position as i64 + 1) / (2 * of as i64),
        };
        let (row, _) = Fixture {
            age,
            ..Fixture::new(&format!("lib{library}"), 0)
        }
        .create()
        .await?;
        packages::record(row.id, registry(library), &package(library)).await?;
        let id = row.id;
        // Read over the last twenty hours, as hourly scans leave them.
        let scanned = laravel::now().minus((library as i64 % 20).hours()).timestamp();
        db::query!("UPDATE library_versions SET scanned_at = {scanned}, read_at = {scanned} WHERE library_id = {id}")
            .update()
            .await?;
        db::query!("INSERT INTO query_stats (library_id, day, queries) VALUES ({id}, {today}, {queries})")
            .insert()
            .await?;
    }
    Ok(())
}

/// Each feed has a place to read from.
async fn cursors() -> laravel::Result<()> {
    // Each package was last asked a day ago.
    let now = laravel::now().minus(1.days()).timestamp();
    let mut rows: Vec<(String, &str)> = [
        ("npm", "1"),
        ("pypi", "1"),
        ("go", "1"),
        ("packagist", "1"),
        ("rubygems", "1"),
    ]
    .map(|(feed, cursor)| (feed.to_owned(), cursor))
    .into();
    for library in 0..LIBRARIES {
        if let "crates" | "maven" = registry(library) {
            rows.push((format!("{}:{}", registry(library), package(library)), "1.0.0"));
        }
    }
    for (feed, cursor) in rows {
        db::query!("INSERT INTO feed_cursors (feed, cursor, failures, updated_at) VALUES ({feed}, {cursor}, 0, {now})")
            .insert()
            .await?;
    }
    Ok(())
}

fn released(registry_name: &str) -> impl Iterator<Item = (usize, String)> {
    (0..LIBRARIES)
        .filter(move |&library| releases(library) && registry(library) == registry_name)
        .map(|library| (library, package(library)))
}

/// Every registry's answer on the day, and GitHub's.
fn network() -> HttpFake {
    let npm: Vec<Value> = released("npm")
        .map(|(library, name)| json!({ "seq": library + 2, "id": name }))
        .collect();
    let pypi: String = released("pypi")
        .map(|(library, name)| {
            format!(
                "<value><array><data>\n<value><string>{name}</string></value>\n<value><string>1.0.1</string></value>\
                 <value><int>1</int></value>\n<value><string>new release</string></value>\n\
                 <value><int>{}</int></value>\n</data></array></value>\n",
                library + 2
            )
        })
        .collect();
    let go: String = released("go")
        .map(|(_, name)| {
            json!({ "Path": name, "Version": "v1.0.1", "Timestamp": "2026-01-01T00:00:00Z" }).to_string() + "\n"
        })
        .collect();
    let packagist: Vec<Value> = released("packagist")
        .map(|(_, name)| json!({ "type": "update", "package": name, "time": 2 }))
        .collect();
    let gems: String = released("rubygems")
        .map(|(_, name)| format!("{name} 1.0.1 abc\n"))
        .collect();
    let gems = format!("\n{gems}");
    let newest = |url: &str| if releases(number(url)) { "1.0.1" } else { "1.0.0" };
    client::fake()
        .with(
            "*replicate.npmjs.com*",
            move |_: &Request| json!({ "results": npm, "last_seq": 2000 }),
        )
        .with("*pypi.org/pypi", move |_: &Request| {
            client::response().body(format!(
                "<?xml version='1.0'?>\n<methodResponse>\n<params>\n<param>\n<value><array><data>\n{pypi}\
                 </data></array></value>\n</param>\n</params>\n</methodResponse>\n"
            ))
        })
        .with("*index.golang.org*", move |_: &Request| {
            client::response().body(go.clone())
        })
        .with(
            "*packagist.org*",
            move |_: &Request| json!({ "actions": packagist, "timestamp": 30_000 }),
        )
        .with("*rubygems.org/versions", move |request: &Request| {
            match request.method() == "HEAD" {
                true => client::response().header("content-length", &gems.len().to_string()),
                false => client::response().status(206).body(gems.clone()),
            }
        })
        .with("*index.crates.io*", move |request: &Request| {
            client::response().body(json!({ "vers": newest(request.url()), "yanked": false }).to_string())
        })
        .with("*repo1.maven.org*", move |request: &Request| {
            let artifact = request.url().rsplit('/').nth(1).unwrap_or_default();
            client::response().body(format!("<latest>{}</latest>", newest(artifact)))
        })
        .with("*api.github.com/graphql", |request: &Request| {
            let query = request.data()["query"].as_str().unwrap_or_default().to_owned();
            let data: serde_json::Map<String, Value> = query
                .split("name: \"lib")
                .skip(1)
                .enumerate()
                .map(|(alias, rest)| (format!("r{alias}"), repository(number(rest))))
                .collect();
            json!({ "data": data })
        })
}

fn moved(library: usize) -> bool {
    releases(library) || commits_code(library)
}

fn repository(library: usize) -> Value {
    let head = if moved(library) { NEW } else { OLD };
    let tree = if changes_docs(library) { "d2" } else { "d1" };
    json!({ "defaultBranchRef": { "target": { "oid": head, "tree": { "oid": "root", "entries": [
        { "name": "docs", "type": "tree", "oid": tree },
        { "name": "src", "type": "tree", "oid": head },
    ] } } } })
}

#[derive(Debug, PartialEq)]
struct Day {
    remote: u64,
    runs: u64,
    /// Requests to registries; not in `remote`, as no version is checked by one.
    feed_requests: usize,
    /// Libraries whose changed docs a check or the scan reached.
    docs_reached: usize,
}

/// A day of 15-minute ticks; with the feeds on, an hourly head scan and one pull of each feed at 04:00.
async fn day(app: &Application, feeds: bool) -> laravel::Result<Day> {
    app.freeze_second();
    catalogue(feeds).await?;
    cursors().await?;
    let _git = remotes(|url| moved(number(url)));
    let http = network();
    let start = laravel::now().timestamp();
    let mut feed_requests = 0;
    for tick in 0..96 {
        app.travel(15.minutes());
        if feeds && tick % 4 == 0 {
            heads::scan(LIBRARIES, false).await?;
        }
        if feeds && tick == 15 {
            let before = http.recorded().len();
            for (feed, run) in feeds::run_all(false).await? {
                assert_eq!(run?.matched, released(&feed).count() as u64, "{feed}");
            }
            feed_requests = http.recorded().len() - before;
        }
        refresh::run_due().await?;
    }
    let rows = db::query!("SELECT name, SUM(count)::bigint AS total FROM catalogue_counters GROUP BY name")
        .select()
        .await?;
    let mut counts = std::collections::HashMap::new();
    for row in &rows {
        counts.insert(row.try_get::<String>("name")?, row.try_get::<i64>("total")? as u64);
    }
    let count = |name: &str| counts.get(name).copied().unwrap_or(0);
    Ok(Day {
        remote: count("remote_check") + count("github_api") + count("github_graphql"),
        runs: count("refresh_run"),
        feed_requests,
        docs_reached: checked_since(start)
            .await?
            .iter()
            .filter(|name| changes_docs(number(name)))
            .count(),
    })
}

#[laravel::test(app = feeds_off)]
async fn simulated_catalogue_cuts_remote_checks_fivefold(app: Application) -> laravel::Result<()> {
    let before = day(&app, false).await?;
    // A second application has a database, a queue and a clock of its own.
    let second = feeds_on();
    let after = second.scope(async || day(&second, true).await).await?;
    println!("before {before:?}\nafter  {after:?}");

    assert!(after.remote * 5 <= before.remote, "{before:?} {after:?}");
    // A release of a library the head scan watches starts no run by itself: the next scan applies
    // the documentation gate. So the runs after are the 20 whose docs change and the 3 moved
    // libraries whose safety net fell due in the day.
    assert_eq!(
        (before, after),
        (
            Day {
                remote: 786,
                runs: 43,
                feed_requests: 0,
                docs_reached: 9
            },
            Day {
                remote: 56,
                runs: 23,
                feed_requests: 291,
                docs_reached: 20
            }
        )
    );
    Ok(())
}
