use app::config::ondemand::OnDemand;
use app::models::{Library, LibraryOrigin};
use laravel::testing::prelude::*;

fn with_token() -> Application {
    app::testing::configure()
        .with_env("GITHUB_TOKEN", "ghp_secret_value")
        .create()
}

fn with_deny_list() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_DENY", "/evil/*, /bad/x")
        .create()
}

#[laravel::test(app = with_token)]
async fn defaults_are_conservative(_app: Application) {
    let config = OnDemand::current();

    assert!(!config.enabled);
    assert_eq!(config.hosts, ["github.com", "gitlab.com", "bitbucket.org"]);
    assert!(config.deny.is_empty() && config.allow.is_empty());
    assert_eq!((config.per_ip_per_hour, config.global_per_hour), (10, 60));
    assert_eq!(config.max_pending, 20);
    assert_eq!((config.eta_seconds, config.resolve_seconds), (90, 6));
    assert_eq!(
        (config.miss_ttl_minutes, config.reject_ttl_hours, config.retry_minutes),
        (60, 24, 60)
    );
    assert_eq!(
        (config.max_snippets, config.max_files, config.max_bytes),
        (5000, 500, 20_000_000)
    );
    assert!(!config.llmstxt);
    assert_eq!((config.stale_minutes, config.name_ttl_hours), (15, 24));
    assert_eq!(config.min_stars_search, 100);
    assert_eq!(config.github_token, "ghp_secret_value");
    let printed = format!("{config:?}");
    assert!(!printed.contains("ghp_secret_value"), "{printed}");
    assert!(printed.contains("max_pending"), "{printed}");
}

#[laravel::test(app = with_deny_list)]
async fn env_overrides_lists(_app: Application) {
    assert_eq!(OnDemand::current().deny, ["/evil/*", "/bad/x"]);
}

#[laravel::test]
async fn a_new_library_is_operator_origin(_app: Application) -> laravel::Result<()> {
    let library = Library::factory().create().await?;

    assert_eq!(library.origin, LibraryOrigin::Operator);
    assert_eq!(Library::find_or_fail(library.id).await?.origin, LibraryOrigin::Operator);
    Ok(())
}
