use app::config::catalogue::Catalogue;
use laravel::testing::prelude::*;

fn with_budget() -> Application {
    app::testing::configure()
        .with_env("CATALOGUE_WEEKLY_TOKENS", "5000000")
        .create()
}

#[laravel::test]
async fn defaults_are_off_and_closed(_app: Application) {
    let config = Catalogue::current();

    assert!(!config.discover && !config.feeds);
    assert_eq!((config.max_inflight, config.max_per_week), (2, 200));
    assert_eq!(config.weekly_tokens, 0);
    assert_eq!(config.min_free_bytes, 50_000_000_000);
    assert_eq!(config.disk_path, "");
    assert_eq!(config.depth_pages, 30);
    assert_eq!((config.quiet_runs, config.quiet_factor), (3, 1.5));
    assert_eq!(config.safety_net_days, 30);
    assert_eq!(
        (config.feed_max_events, config.feed_max_bytes, config.feed_max_seconds),
        (5000, 8_000_000, 120)
    );
}

#[laravel::test(app = with_budget)]
async fn env_sets_the_token_budget(_app: Application) {
    assert_eq!(Catalogue::current().weekly_tokens, 5_000_000);
}
