use app::config::ondemand::OnDemand;
use app::ondemand::{name, policy};
use context9_core::LibraryId;
use laravel::testing::prelude::*;

#[test]
fn plausible_names() {
    for good in [
        "pino",
        "@scope/pkg",
        "Next.js",
        "a",
        "monolog/monolog",
        "github.com/gin-gonic/gin",
    ] {
        assert_eq!(name::plausible(good), Some(good), "{good}");
    }
    assert_eq!(name::plausible("  pino \n"), Some("pino"));
    let long = "a".repeat(101);
    for bad in [
        "react hooks",
        "",
        "   ",
        long.as_str(),
        "a\0b",
        "../x",
        "a/../x",
        "--upload-pack=x",
        "é",
        "-x",
        "pino\u{2024}js",
        "p\u{0456}no",
        ".hidden",
        "a:b",
        "a%2Fb",
    ] {
        assert_eq!(name::plausible(bad), None, "{bad:?}");
    }
    assert_eq!(name::plausible(&"a".repeat(100)).map(str::len), Some(100));
}

#[test]
fn names_match() {
    assert!(name::is_match("next", "Next.js", "/vercel/next.js"));
    assert!(name::is_match("nextjs", "Next.js", "/vercel/next.js"));
    assert!(name::is_match("Next.js", "next", "/vercel/next"));
    assert!(!name::is_match("react", "react-router", "/remix-run/react-router"));
    assert!(name::is_match("pino", "x", "/github.com/pinojs~pino"));
    assert!(name::is_match("itsdangerous", "ItsDangerous", "/pallets/itsdangerous"));
    assert!(name::is_match("js", "JS", "/acme/js"));
    assert!(!name::is_match("@", "", "/acme/x"), "an empty name matches nothing");
    assert_eq!(name::normalize("Next.js"), "next");
    assert_eq!(name::normalize("js"), "js");
    assert_eq!(name::normalize("React-DOM"), "reactdom");
}

#[test]
fn github_repo_maps_plain_ids_only() {
    let repo = |id: &str| name::github_repo(&id.parse::<LibraryId>().unwrap());
    let pino = Some(("pinojs".to_owned(), "pino".to_owned()));
    assert_eq!(repo("/pinojs/pino"), pino);
    assert_eq!(repo("/pinojs/pino/v9"), pino);
    assert_eq!(repo("/PinoJS/Pino@9.1.0"), pino);
    assert_eq!(
        repo("/vercel/next.js"),
        Some(("vercel".to_owned(), "next.js".to_owned()))
    );
    for id in [
        "/websites/foo",
        "/llmstxt/x",
        "/openapi/x",
        "/github.com/a~b",
        "/github.com/x",
        "/a/--x",
        "/-a/x",
        "/a/x~y",
        "/a/%2e%2e",
        "/a/..",
    ] {
        assert_eq!(repo(id), None, "{id}");
    }
}

fn denying() -> Application {
    app::testing::configure().with_env("ONDEMAND_DENY", "/evil/*").create()
}

fn allowing() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_ALLOW", "/pallets/*")
        .with_env("ONDEMAND_DENY", "/pallets/secret")
        .create()
}

fn bad_glob() -> Application {
    app::testing::configure().with_env("ONDEMAND_DENY", "/evil/[").create()
}

fn github_only() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_HOSTS", "github.com")
        .create()
}

#[laravel::test(app = denying)]
async fn deny_globs(_app: Application) {
    let config = OnDemand::current();
    assert!(!policy::slug_allowed("/evil/x", &config));
    assert!(!policy::slug_allowed("/EVIL/X", &config));
    assert!(policy::slug_allowed("/good/x", &config));
    assert!(policy::slug_allowed("/evilish/x", &config));
}

#[laravel::test(app = allowing)]
async fn allow_list_admits_only_matches_and_deny_wins(_app: Application) {
    let config = OnDemand::current();
    assert!(policy::slug_allowed("/pallets/click", &config));
    assert!(!policy::slug_allowed("/pinojs/pino", &config));
    assert!(!policy::slug_allowed("/pallets/secret", &config));
}

#[laravel::test(app = bad_glob)]
async fn a_broken_deny_glob_admits_nothing(_app: Application) {
    assert!(!policy::slug_allowed("/good/x", &OnDemand::current()));
}

#[laravel::test]
async fn hosts_match_exactly(_app: Application) {
    let config = OnDemand::current();
    assert!(policy::host_allowed("https://github.com/o/r", &config));
    assert!(policy::host_allowed("https://www.github.com/o/r", &config));
    assert!(policy::host_allowed("https://GitLab.com/o/r", &config));
    assert!(!policy::host_allowed("https://evil.test/o/r", &config));
    assert!(!policy::host_allowed("https://github.com.evil.test/o/r", &config));
    assert!(!policy::host_allowed("https://evilgithub.com/o/r", &config));
    assert!(!policy::host_allowed("not a url", &config));
    assert!(!policy::host_allowed("https://github.com:8443/o/r", &config), "a port");
    assert!(!policy::host_allowed("https://www.www.github.com/o/r", &config));
}

#[laravel::test(app = github_only)]
async fn hosts_follow_the_setting(_app: Application) {
    let config = OnDemand::current();
    assert!(policy::host_allowed("https://github.com/o/r", &config));
    assert!(!policy::host_allowed("https://gitlab.com/o/r", &config));
}
