use std::path::Path;

use laravel::http::middleware::Throttle;
use laravel::testing::prelude::*;

const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; \
                   frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

/// The app rendering as in production, from the assets `npm run build` writes, with routes that
/// fail. Rendering follows `APP_DEBUG`; `APP_ENV` stays `testing`, as `refresh_database` refuses to
/// run in `production` (`scripts/image-smoke.sh` runs the release image in `production`).
fn production() -> Application {
    assert!(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("public/build/manifest.json")
            .exists(),
        "public/build/manifest.json is missing: run `npm run build` before `cargo test`"
    );

    app::testing::configure()
        .with_env("APP_DEBUG", "false")
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/forbidden", forbidden);
                route
                    .get("/throttled", async || "ok")
                    .middleware(Throttle::per_minute(1).bucket("web-shell"));
                route.get("/panics", panics);
            });
        })
        .create()
}

async fn forbidden() -> laravel::Result<&'static str> {
    Err(laravel::abort(403))
}

async fn panics() -> &'static str {
    panic!("the secret panic text")
}

#[laravel::test(app = production)]
async fn home_renders_html(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_header_contains("content-type", "text/html")
        .assert_see_html(r#"<div id="app""#)
        .assert_see_html("/build/assets/");
}

#[laravel::test(app = production)]
async fn unknown_web_path_renders_the_error_page(app: Application) {
    app.get("/nope")
        .header("accept", "text/html")
        .await
        .assert_not_found()
        .assert_header_contains("content-type", "text/html")
        .assert_inertia()
        .component("Error")
        .equals("error.status", 404);

    app.get("/nope")
        .header("accept", "application/json")
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "message": "Not Found" }));
}

#[laravel::test(app = production)]
async fn forbidden_and_throttled_render(app: Application) {
    app.get("/forbidden")
        .header("accept", "text/html")
        .await
        .assert_forbidden()
        .assert_inertia()
        .component("Error")
        .equals("error.status", 403);

    app.get("/throttled").await.assert_ok();
    let throttled = app.get("/throttled").header("accept", "text/html").await;
    throttled.assert_too_many_requests();
    let wait: u64 = throttled
        .header("retry-after")
        .expect("a Retry-After header")
        .parse()
        .unwrap();
    throttled
        .assert_inertia()
        .component("Error")
        .equals("error.status", 429)
        .equals("retryAfter", wait);
}

#[laravel::test(app = production)]
async fn server_error_renders_without_leaking(app: Application) {
    let response = app.get("/panics").header("accept", "text/html").await;

    response
        .assert_internal_server_error()
        .assert_dont_see("the secret panic text")
        .assert_dont_see("web_shell.rs")
        .assert_dont_see("src/");
    response.assert_inertia().component("Error").equals("error.status", 500);
}

/// Browsers get JSON here too: MCP clients read a 404 on `/.well-known/` as "no OAuth".
#[laravel::test(app = production)]
async fn api_and_mcp_keep_json_404(app: Application) {
    for path in ["/api/v9/nothing", "/mcp/nothing", "/.well-known/openid-configuration"] {
        app.get(path)
            .header("accept", "text/html")
            .await
            .assert_not_found()
            .assert_json(json!({ "error": "not_found" }));
    }
}

#[laravel::test(app = production)]
async fn security_headers_present(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_header("content-security-policy", CSP)
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("referrer-policy", "same-origin")
        .assert_header("x-frame-options", "DENY");
}

#[laravel::test(app = production)]
async fn no_external_hosts(app: Application) {
    let own = laravel::config().app.url.clone();
    // Page props are JSON, whose slashes may be escaped.
    let body = app.get("/").await.assert_ok().text().replace(r"\/", "/");

    let foreign: Vec<&str> = body
        .match_indices("http")
        .map(|(at, _)| &body[at..])
        .filter(|rest| rest.starts_with("http://") || rest.starts_with("https://"))
        .map(|rest| rest.split(['"', '\'', ' ', ')', '>', '<']).next().unwrap_or(rest))
        .filter(|url| *url != own && !url.starts_with(&format!("{own}/")))
        .collect();
    assert!(foreign.is_empty(), "/ links to other hosts: {foreign:?}");
}
