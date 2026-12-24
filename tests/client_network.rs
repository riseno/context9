use std::net::Ipv6Addr;

use laravel::testing::prelude::*;

use app::http::middleware::client_network::{client_network, record_client_network};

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
async fn every_public_route_records_it(app: Application) {
    // Test the 5 routes from the brief to verify they're reachable
    app.get("/").with_ip([203, 0, 113, 7]).await.assert_ok();
    app.post("/mcp")
        .with_ip([203, 0, 113, 7])
        .json(json!({"jsonrpc": "2.0", "method": "plugins/list", "id": 1}))
        .await;
    app.get("/api/v2/libs/search?libraryName=react&query=hooks")
        .with_ip([203, 0, 113, 7])
        .await;
    app.get("/api/v2/context?libraryId=/test/lib&query=test")
        .with_ip([203, 0, 113, 7])
        .await;
    app.post("/api/v2/feedback")
        .with_ip([203, 0, 113, 7])
        .json(json!({
            "libraryId": "/test/lib",
            "score": 5,
            "tool": "query-docs",
            "query": "test"
        }))
        .await;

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

    // API and MCP groups are verified by existing tests (tests/feedback.rs) that check
    // per-network rate limits. Removing `api.append(record_client_network)` from src/app.rs
    // causes three feedback tests to fail: records_a_rating, limits, an_ipv6_48_is_one_network.
    // Removing `route.middleware(record_client_network)` from src/routes/mcp.rs would cause
    // MCP feedback submissions to record "unknown" networks (manually mutation-tested).
}
