mod support;

use std::net::Ipv6Addr;

use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;

use app::http::middleware::client_network::{client_network, record_client_network};

fn enabled() -> Application {
    app::testing::configure().with_env("FEEDBACK_ENABLED", "true").create()
}

/// `app` with `GET /test-network` answering the client network it recorded.
fn with_test_route(app: ApplicationBuilder) -> Application {
    app.with_routing(|routing, _| {
        routing.routes(|route| {
            route.middleware(record_client_network).group(|route| {
                route.get("/test-network", || async { client_network() });
            });
        });
    })
    .create()
}

fn app_with_test_route() -> Application {
    with_test_route(app::testing::configure())
}

fn trusted() -> Application {
    with_test_route(app::testing::configure().with_env("TRUSTED_PROXIES", "172.18.0.0/16"))
}

fn on_cloud() -> Application {
    with_test_route(
        app::testing::configure()
            .with_env("LARAVEL_CLOUD", "true")
            .with_env("TRUSTED_PROXIES", ""),
    )
}

fn on_cloud_with_the_fallback() -> Application {
    with_test_route(
        app::testing::configure()
            .with_env("LARAVEL_CLOUD", "true")
            .with_env("TRUSTED_PROXIES", support::cloud_fallback_proxies()),
    )
}

/// `src/app.rs` sets no proxies for an empty list, so the framework's Cloud default holds: the
/// calling proxy is trusted, and what a caller put before the address it saw is ignored.
#[laravel::test(app = on_cloud)]
async fn on_laravel_cloud_an_empty_list_trusts_the_calling_proxy(app: Application) {
    let response = app
        .get("/test-network")
        .with_ip([10, 0, 3, 7])
        .header("x-forwarded-for", "1.1.1.1, 198.51.100.7")
        .await;

    response.assert_ok().assert_see_text("198.51.100.7");
}

/// With the fallback list, a Cloudflare address after the client's is skipped too.
#[laravel::test(app = on_cloud_with_the_fallback)]
async fn the_cloudflare_fallback_skips_an_edge_hop(app: Application) {
    let response = app
        .get("/test-network")
        .with_ip([10, 0, 3, 7])
        .header("x-forwarded-for", "1.1.1.1, 198.51.100.7, 172.70.1.2")
        .await;

    response.assert_ok().assert_see_text("198.51.100.7");
}

/// Workers' subrequests come from `2a06:98c0::/29`: trusted, a Worker could name any client.
#[laravel::test(app = on_cloud_with_the_fallback)]
async fn the_fallback_does_not_believe_a_workers_address(app: Application) {
    let response = app
        .get("/test-network")
        .with_ip([10, 0, 3, 7])
        .header("x-forwarded-for", "9.9.9.9, 2a06:98c0:3600::103")
        .await;

    response.assert_ok().assert_see_text("2a06:98c0:3600::/48");
}

#[laravel::test(app = app_with_test_route)]
async fn forwarded_for_is_ignored_when_no_proxy_is_trusted(app: Application) {
    let response = app
        .get("/test-network")
        .with_ip([203, 0, 113, 9])
        .header("x-forwarded-for", "1.2.3.4")
        .await;

    response.assert_ok().assert_see_text("203.0.113.9");
}

#[laravel::test(app = trusted)]
async fn trusted_proxy_exposes_the_last_hop(app: Application) {
    let response = app
        .get("/test-network")
        .with_ip([172, 18, 0, 2])
        .header("x-forwarded-for", "10.0.0.1, 198.51.100.7")
        .await;

    response.assert_ok().assert_see_text("198.51.100.7");
}

#[laravel::test(app = trusted)]
async fn a_spoofed_chain_through_the_proxy_cannot_choose_its_network(app: Application) {
    let response = app
        .get("/test-network")
        .with_ip([172, 18, 0, 2])
        .header("x-forwarded-for", "1.1.1.1, 2.2.2.2, 198.51.100.7")
        .await;

    response.assert_ok().assert_see_text("198.51.100.7");
}

#[laravel::test(app = app_with_test_route)]
async fn ipv6_hosts_in_one_48_share_a_network(app: Application) {
    let first = app
        .get("/test-network")
        .with_ip(Ipv6Addr::new(0x2001, 0xdb8, 1, 0, 0, 0, 0, 1))
        .await
        .text();

    let second = app
        .get("/test-network")
        .with_ip(Ipv6Addr::new(0x2001, 0xdb8, 1, 0xffff, 0, 0, 0, 1))
        .await
        .text();

    assert_eq!(first, second, "both in 2001:db8:1::/48");

    let third = app
        .get("/test-network")
        .with_ip(Ipv6Addr::new(0x2001, 0xdb8, 2, 0, 0, 0, 0, 1))
        .await
        .text();

    assert_ne!(first, third, "different /48");
}

#[laravel::test]
async fn web_routes_record_it(_app: Application) {
    // Web group: probe route verifies middleware.web() registration.
    // Removing `web.append(record_client_network)` from src/app.rs causes this to fail.
    let test_web = app::testing::configure()
        .with_routing(|routing, _| {
            routing.web(|web| {
                web.get("/test-web", || async { client_network() });
            });
        })
        .create();
    let web_net = test_web.get("/test-web").with_ip([203, 0, 113, 8]).await.text();
    assert_ne!(web_net, "unknown", "web group must record client network");
}

#[laravel::test(app = enabled)]
async fn api_routes_record_it(app: Application) -> laravel::Result<()> {
    use app::models::{Feedback, Library, LibraryOrigin, LibraryState, LibraryVersion, VersionState, feedback};
    use laravel::model::create;

    // Create a served library
    let library = create!(Library::factory() {
        slug: "/test/lib",
        origin: LibraryOrigin::Operator,
        state: LibraryState::Active,
        stars: 500
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1
    })
    .await?;

    // POST /api/v2/feedback from 203.0.113.7
    app.post("/api/v2/feedback")
        .with_ip([203, 0, 113, 7])
        .json(json!({
            "libraryId": "/test/lib",
            "score": 4,
            "issue": "missing",
            "tool": "query-docs",
            "query": "test query",
            "comment": "test comment"
        }))
        .await
        .assert_ok();

    // The stored network is the hash of 203.0.113.7's; without the middleware it would be `unknown`'s.
    let feedbacks = Feedback::all().await?;
    assert_eq!(feedbacks.len(), 1);
    assert_eq!(
        feedbacks[0].network,
        feedback::network_hash("203.0.113.7"),
        "api group must record client network"
    );
    Ok(())
}

#[laravel::test(app = enabled)]
async fn mcp_routes_record_it(app: Application) -> laravel::Result<()> {
    use app::models::{Feedback, Library, LibraryOrigin, LibraryState, LibraryVersion, VersionState, feedback};
    use laravel::model::create;

    // Create a served library
    let library = create!(Library::factory() {
        slug: "/test/lib",
        origin: LibraryOrigin::Operator,
        state: LibraryState::Active,
        stars: 500
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1
    })
    .await?;

    // POST /mcp with submit-docs-feedback tool call from 198.51.100.7
    app.post("/mcp")
        .with_ip([198, 51, 100, 7])
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "submit-docs-feedback",
                "arguments": {
                    "libraryId": "/test/lib",
                    "score": 5,
                    "tool": "query-docs",
                    "query": "test query",
                    "comment": "test comment"
                }
            }
        }))
        .await
        .assert_ok();

    // The stored network is the hash of 198.51.100.7's; without the middleware it would be `unknown`'s.
    let feedbacks = Feedback::all().await?;
    assert_eq!(feedbacks.len(), 1);
    assert_eq!(
        feedbacks[0].network,
        feedback::network_hash("198.51.100.7"),
        "mcp route must record client network"
    );
    Ok(())
}

fn on_demand_on_a_database_queue() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("WORKFLOW_STORE", "database")
        .with_env("ONDEMAND_ENABLED", "true")
        .create()
}

/// The queue stores the context's values with each job and workflow run, so the caller's address
/// must be out of the context when a lookup starts one.
#[laravel::test(app = on_demand_on_a_database_queue)]
async fn a_lookup_leaves_the_callers_address_out_of_jobs_and_runs(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake()
        .with(
            "api.github.com/repos/acme/widget",
            json!({ "stargazers_count": 500, "license": { "spdx_id": "MIT" } }),
        )
        .with("*", 404);

    app.get("/api/v2/context?libraryId=/acme/widget&query=forms")
        .with_ip([203, 0, 113, 9])
        .await
        .assert_status(202);

    let jobs = laravel::db::query!("SELECT row_to_json(jobs)::text FROM jobs")
        .select_as::<String>()
        .await?;
    let runs = laravel::db::query!("SELECT row_to_json(workflow_runs)::text FROM workflow_runs")
        .select_as::<String>()
        .await?;
    assert!(!jobs.is_empty() && !runs.is_empty(), "the lookup queued its run");
    for row in jobs.iter().chain(&runs) {
        assert!(
            !row.contains("203.0.113.9"),
            "a job or run holds the caller's address: {row}"
        );
    }
    Ok(())
}

#[laravel::test]
async fn the_callers_values_are_back_after_a_start(_app: Application) {
    laravel::context::add_hidden("client_net", "203.0.113.9");

    let inside = app::http::middleware::client_network::without_caller(async { client_network() }).await;

    assert_eq!(inside, "unknown");
    assert_eq!(client_network(), "203.0.113.9");
}
