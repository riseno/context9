use app::feeds::golang::Golang;
use app::feeds::{self, Feed, Limits, Pulled, Release};
use app::models::FeedCursor;
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;
use serde_json::json;

const INDEX: &str = include_str!("fixtures/feeds/go-index.jsonl");
const SINCE: &str = "2026-12-30T18:46:00Z";

const LIMITS: Limits = Limits {
    max_events: 2000,
    max_bytes: 1_000_000,
    max_seconds: 30,
};

async fn pull_since(cursor: &str, body: &str, limits: Limits) -> laravel::Result<Pulled> {
    let _http = client::fake().with("index.golang.org/*", body);
    Golang.pull(Some(cursor), None, &limits).await
}

fn release(name: &str, version: &str) -> Release {
    Release {
        registry: "go",
        name: name.to_owned(),
        version: version.to_owned(),
    }
}

fn line(path: &str, version: &str, second: u8) -> String {
    format!("{{\"Path\":\"{path}\",\"Version\":\"{version}\",\"Timestamp\":\"2026-12-30T18:47:0{second}.5Z\"}}\n")
}

#[laravel::test]
async fn lines_become_releases_and_the_cursor_is_the_last_timestamp(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("index.golang.org/*", INDEX);

    let pulled = Golang.pull(Some(SINCE), None, &LIMITS).await?;

    assert_eq!(pulled.releases.len(), 50);
    assert_eq!(
        pulled.releases[0],
        release(
            "github.com/tencEntcloud/tencentcloud-sdk-go/tencentcloud/common",
            "v1.0.383"
        )
    );
    let last: serde_json::Value = serde_json::from_str(INDEX.lines().last().expect("lines"))?;
    assert_eq!(pulled.cursor, last["Timestamp"].as_str().expect("timestamp"));
    http.assert_sent(|request| request.url() == format!("https://index.golang.org/index?since={SINCE}&limit=2000"));
    Ok(())
}

#[laravel::test]
async fn a_short_page_is_caught_up(_app: Application) -> laravel::Result<()> {
    let body = line("a.com/one", "v1.0.0", 1) + &line("github.com/acme/mono/v2/sub", "v2.0.0", 2);

    let pulled = pull_since(SINCE, &body, LIMITS).await?;
    assert!(pulled.caught_up);
    assert_eq!(pulled.releases[1], release("github.com/acme/mono/v2/sub", "v2.0.0"));

    let full = pull_since(
        SINCE,
        &body,
        Limits {
            max_events: 2,
            ..LIMITS
        },
    )
    .await?;
    assert!(!full.caught_up);

    let empty = pull_since(SINCE, "", LIMITS).await?;
    assert_eq!((empty.cursor.as_str(), empty.caught_up), (SINCE, true));
    Ok(())
}

#[laravel::test]
async fn a_first_run_asks_from_now(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("index.golang.org/*", "");
    let before = laravel::now().timestamp();

    let pulled = Golang.pull(None, None, &LIMITS).await?;

    let since: laravel::time::Timestamp = pulled.cursor.parse()?;
    assert!(before <= since && since <= laravel::now().timestamp());
    http.assert_sent(|request| request.url().contains(&format!("since={}&", pulled.cursor)));
    Ok(())
}

#[laravel::test]
async fn a_malformed_line_is_skipped_not_fatal(_app: Application) -> laravel::Result<()> {
    let body = line("a.com/one", "v1.0.0", 1) + "not json\n" + &line("a.com/two", "v1.0.0", 2);
    let _http = client::fake().with("index.golang.org/*", body.as_str());

    assert_eq!(feeds::run_feed(&Golang, false).await?.events, 2);

    let stored = FeedCursor::first_where(FeedCursor::feed.eq("go"))
        .await?
        .expect("stored");
    assert_eq!(
        (stored.failures, stored.cursor.as_deref()),
        (0, Some("2026-12-30T18:47:02.5Z"))
    );
    Ok(())
}

#[laravel::test]
async fn an_answer_that_cannot_be_read_is_an_error(_app: Application) -> laravel::Result<()> {
    // Keeping the cursor on a page of nothing readable would never move it, silently.
    assert!(pull_since(SINCE, "<html>\n", LIMITS).await.is_err());

    let _http = client::fake().with("index.golang.org/*", 503);
    let error = Golang.pull(Some(SINCE), None, &LIMITS).await.expect_err("503");
    assert!(error.to_string().contains("503"), "{error}");
    Ok(())
}

#[laravel::test]
async fn a_pull_reads_successive_pages_until_caught_up_or_full(_app: Application) -> laravel::Result<()> {
    // 2,100 lines, one a second, served from `since` on, its own line included.
    let at = |n: usize| format!("2026-12-30T19:{:02}:{:02}Z", n / 60, n % 60);
    let index = || {
        client::fake().with("index.golang.org/*", move |request: &Request| {
            let (_, query) = request.url().split_once("since=").expect("since");
            let (since, limit) = query.split_once("&limit=").expect("limit");
            let body: String = (0..2100)
                .filter(|&n| at(n).as_str() >= since)
                .take(limit.parse().expect("a number"))
                .map(|n| {
                    json!({ "Path": format!("a.com/m{n}"), "Version": "v1.0.0", "Timestamp": at(n) }).to_string() + "\n"
                })
                .collect();
            client::response().body(body)
        })
    };
    let pull = async |max_events| {
        let limits = Limits { max_events, ..LIMITS };
        Golang.pull(Some("2026-12-30T19:00:00Z"), None, &limits).await
    };

    let http = index();
    let all = pull(5000).await?;
    assert_eq!(all.releases.len(), 2100);
    assert_eq!((all.cursor, all.caught_up), (at(2099), true));
    http.assert_sent_count(2);

    let _http = index();
    let full = pull(2050).await?;
    assert_eq!(full.releases.len(), 2050);
    assert_eq!((full.cursor, full.caught_up), (at(2049), false));
    Ok(())
}
