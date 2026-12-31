use app::feeds::pypi::Pypi;
use app::feeds::{Feed, Limits, Pulled, Release};
use laravel::http::client;
use laravel::testing::prelude::*;

const CHANGELOG: &str = include_str!("fixtures/feeds/pypi-changelog.xml");
const LAST_SERIAL: &str = include_str!("fixtures/feeds/pypi-last-serial.xml");

const LIMITS: Limits = Limits {
    max_events: 1000,
    max_bytes: 1_000_000,
    max_seconds: 30,
};

async fn pull_since(cursor: &str, body: &str, limits: Limits) -> laravel::Result<Pulled> {
    let _http = client::fake().with("pypi.org/pypi", body);
    Pypi.pull(Some(cursor), None, &limits).await
}

fn release(name: &str, version: &str) -> Release {
    Release {
        registry: "pypi",
        name: name.to_owned(),
        version: version.to_owned(),
    }
}

/// A changelog answer of `(name, version, serial)` rows; an empty version is `<nil/>`.
fn changelog(rows: &[(&str, &str, u64)]) -> String {
    let rows: String = rows
        .iter()
        .map(|(name, version, serial)| {
            let version = match *version {
                "" => "<nil/>".to_owned(),
                version => format!("<string>{version}</string>"),
            };
            format!(
                "<value><array><data>\n<value><string>{name}</string></value>\n<value>{version}</value>\
                 <value><int>1</int></value>\n<value><string>new release</string></value>\n\
                 <value><int>{serial}</int></value>\n</data></array></value>\n"
            )
        })
        .collect();
    format!(
        "<?xml version='1.0'?>\n<methodResponse>\n<params>\n<param>\n<value><array><data>\n{rows}\
         </data></array></value>\n</param>\n</params>\n</methodResponse>\n"
    )
}

#[laravel::test]
async fn first_run_stores_the_last_serial_and_emits_nothing(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("pypi.org/pypi", LAST_SERIAL);

    let pulled = Pypi.pull(None, None, &LIMITS).await?;

    assert_eq!(pulled.cursor, "45998005");
    assert!(pulled.releases.is_empty());
    assert!(pulled.caught_up);
    http.assert_sent(|request| String::from_utf8_lossy(request.body()).contains("changelog_last_serial"));
    Ok(())
}

#[laravel::test]
async fn new_releases_are_deduped_per_version(_app: Application) -> laravel::Result<()> {
    let pulled = pull_since("45995005", CHANGELOG, LIMITS).await?;

    // 38 rows, 12 versions; the `<nil/>` rows name none.
    assert_eq!(pulled.releases.len(), 12);
    assert_eq!(pulled.releases[0], release("cardog", "5.4.0"));
    assert_eq!(pulled.releases[1], release("liquidmetal-physion", "0.1.733"));
    assert_eq!(pulled.releases[11], release("unopy", "0.2.1"));
    Ok(())
}

#[laravel::test]
async fn cursor_is_the_largest_serial(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("pypi.org/pypi", CHANGELOG);

    let pulled = Pypi.pull(Some("45995005"), None, &LIMITS).await?;

    assert_eq!(pulled.cursor, "45995851");
    assert!(pulled.caught_up);
    http.assert_sent(|request| {
        let body = String::from_utf8_lossy(request.body());
        body.contains("<methodName>changelog_since_serial</methodName>") && body.contains("<int>45995005</int>")
    });
    Ok(())
}

#[laravel::test]
async fn nothing_new_keeps_the_cursor(_app: Application) -> laravel::Result<()> {
    let pulled = pull_since("7", &changelog(&[]), LIMITS).await?;

    assert_eq!(pulled.cursor, "7");
    assert!(pulled.releases.is_empty());
    assert!(pulled.caught_up);
    Ok(())
}

#[laravel::test]
async fn names_are_normalised(_app: Application) -> laravel::Result<()> {
    let body = changelog(&[("Django_REST.framework", "1.0", 8), ("django-rest-framework", "1.0", 9)]);

    let pulled = pull_since("7", &body, LIMITS).await?;

    assert_eq!(pulled.releases, [release("django-rest-framework", "1.0")]);
    Ok(())
}

#[laravel::test]
async fn a_cut_pull_resumes_after_its_last_row(_app: Application) -> laravel::Result<()> {
    let body = changelog(&[("a", "1", 8), ("b", "1", 9), ("a", "1", 10), ("c", "1", 11)]);

    let pulled = pull_since(
        "7",
        &body,
        Limits {
            max_events: 2,
            ..LIMITS
        },
    )
    .await?;

    assert_eq!(pulled.releases, [release("a", "1"), release("b", "1")]);
    assert_eq!(pulled.cursor, "10");
    assert!(!pulled.caught_up);
    Ok(())
}

#[laravel::test]
async fn a_body_over_the_cap_keeps_the_complete_rows(_app: Application) -> laravel::Result<()> {
    let body = changelog(&[("a", "1", 8), ("b", "1", 9), ("c", "1", 10)]);
    // Cuts inside the third row.
    let max_bytes = body.find(">c<").expect("third row") as u64;

    let pulled = pull_since("7", &body, Limits { max_bytes, ..LIMITS }).await?;

    assert_eq!(pulled.releases, [release("a", "1"), release("b", "1")]);
    assert_eq!(pulled.cursor, "9");
    assert!(!pulled.caught_up);
    Ok(())
}

#[laravel::test]
async fn a_body_over_the_cap_with_no_complete_row_is_an_error(_app: Application) -> laravel::Result<()> {
    let error = pull_since(
        "45995005",
        CHANGELOG,
        Limits {
            max_bytes: 200,
            ..LIMITS
        },
    )
    .await
    .expect_err("no complete row");
    assert!(error.to_string().contains("200 bytes"), "{error}");
    Ok(())
}

#[laravel::test]
async fn an_answer_that_is_not_a_whole_changelog_is_an_error(_app: Application) -> laravel::Result<()> {
    let fault = "<?xml version='1.0'?>\n<methodResponse>\n<fault>\n<value><struct></struct></value>\n</fault>\n</methodResponse>\n";
    let cut = &CHANGELOG[..CHANGELOG.len() / 2];
    let reshaped = changelog(&[("a", "1", 8)]).replace("<int>8</int>", "<i8>8</i8>");
    for body in [fault, cut, &reshaped, "<html></html>"] {
        assert!(pull_since("7", body, LIMITS).await.is_err(), "{body}");
    }

    let _http = client::fake().with("pypi.org/pypi", 429);
    let error = Pypi.pull(Some("7"), None, &LIMITS).await.expect_err("429");
    assert!(error.to_string().contains("429"), "{error}");
    Ok(())
}

#[laravel::test]
async fn a_row_of_an_unknown_shape_is_skipped(_app: Application) -> laravel::Result<()> {
    let body = changelog(&[("a", "1", 8), ("b", "1", 9), ("c", "1", 10)]).replace("<int>9</int>", "<i8>9</i8>");

    let pulled = pull_since("7", &body, LIMITS).await?;

    assert_eq!(pulled.releases, [release("a", "1"), release("c", "1")]);
    assert_eq!(pulled.cursor, "10");
    Ok(())
}
