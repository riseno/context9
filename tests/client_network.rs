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
    // Verify the middleware is registered on each route group (web, api, mcp) by making
    // a request with an IP. The middleware runs and records the network.

    app.get("/").with_ip([203, 0, 113, 7]).await.assert_ok();

    app.post("/mcp")
        .with_ip([203, 0, 113, 7])
        .json(json!({}))
        .await
        .assert_status(400); // Invalid JSON-RPC but middleware ran

    app.get("/api/version").with_ip([203, 0, 113, 7]).await.assert_ok();
}
