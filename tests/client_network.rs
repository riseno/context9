use std::net::Ipv6Addr;

use laravel::testing::prelude::*;

use app::http::middleware::client_network::{client_network, record_client_network};

fn enabled() -> Application {
    app::testing::configure().with_env("FEEDBACK_ENABLED", "true").create()
}

fn app_with_test_route() -> Application {
    app::testing::configure()
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.middleware(record_client_network).group(|route| {
                    route.get("/test-network", || async { client_network() });
                });
            });
        })
        .create()
}

fn trusted() -> Application {
    app::testing::configure()
        .with_middleware(|middleware, _| {
            middleware.trust_proxies(["172.18.0.0/16"]);
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.middleware(record_client_network).group(|route| {
                    route.get("/test-network", || async { client_network() });
                });
            });
        })
        .create()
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
    use app::models::{Feedback, Library, LibraryOrigin, LibraryState, LibraryVersion, VersionState};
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

    // Assert the stored Feedback row's network is "203.0.113.7"
    let feedbacks = Feedback::all().await?;
    assert_eq!(feedbacks.len(), 1);
    assert_eq!(
        feedbacks[0].network.as_str(),
        "203.0.113.7",
        "api group must record client network"
    );
    Ok(())
}

#[laravel::test(app = enabled)]
async fn mcp_routes_record_it(app: Application) -> laravel::Result<()> {
    use app::models::{Feedback, Library, LibraryOrigin, LibraryState, LibraryVersion, VersionState};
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

    // Assert the stored Feedback row's network is "198.51.100.7"
    let feedbacks = Feedback::all().await?;
    assert_eq!(feedbacks.len(), 1);
    assert_eq!(
        feedbacks[0].network.as_str(),
        "198.51.100.7",
        "mcp route must record client network"
    );
    Ok(())
}
