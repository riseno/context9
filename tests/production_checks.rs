mod support;

use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use app::config::ingest::Ingest;
use app::config::ondemand::OnDemand;
use app::config::production::{self, Production};
use laravel::config::Env;
use laravel::testing::prelude::*;

const GITHUB_TOKEN: &str = "ghp_never_printed_0123456789";
const ADMIN_TOKEN: &str = "admin-token-never-printed-0123456789";
const METRICS_TOKEN: &str = "metrics-token-never-printed-0123456789";

/// A production environment `problems` finds nothing wrong with.
const COMPLETE: [(&str, &str); 10] = [
    ("APP_ENV", "production"),
    ("APP_KEY", "base64:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="),
    ("APP_DEBUG", "false"),
    ("APP_URL", "https://context9.example.com"),
    (
        "DATABASE_URL",
        "postgres://context9:generated-secret@127.0.0.1:1/context9",
    ),
    ("ONDEMAND_ENABLED", "true"),
    ("GITHUB_TOKEN", GITHUB_TOKEN),
    ("INGEST_ADMIN_TOKEN", ADMIN_TOKEN),
    ("TRUSTED_PROXIES", "172.30.0.0/24"),
    ("METRICS_TOKEN", METRICS_TOKEN),
];

/// The complete environment with `overrides`, and nothing from the process or a `.env` file.
fn production_app(overrides: &[(&str, &str)]) -> Application {
    app::configure()
        .replace_env(Env::from_iter(COMPLETE))
        .with_envs(overrides.iter().copied())
        .create()
}

fn problems_with(overrides: &[(&str, &str)]) -> Vec<String> {
    production::problems(production_app(overrides).config())
}

/// The one problem `overrides` make, which names `variable`.
fn the_problem(overrides: &[(&str, &str)], variable: &str) -> String {
    let mut problems = problems_with(overrides);
    assert_eq!(problems.len(), 1, "{overrides:?}: {problems:#?}");
    assert!(problems[0].contains(&format!("`{variable}`")), "{problems:#?}");
    problems.remove(0)
}

#[test]
fn no_problems_for_a_complete_production_environment() {
    let app = production_app(&[]);

    assert_eq!(production::problems(app.config()), Vec::<String>::new());
    assert_eq!(production::refusal(app.config(), &["serve"]), Vec::<String>::new());
}

#[test]
fn empty_github_token_is_a_problem_when_on_demand_is_on() {
    let problem = the_problem(&[("GITHUB_TOKEN", "")], "GITHUB_TOKEN");

    assert!(
        problem.contains("5,000 requests an hour with a token, 60 without"),
        "{problem}"
    );
    assert!(problems_with(&[("GITHUB_TOKEN", ""), ("ONDEMAND_ENABLED", "false")]).is_empty());
}

#[test]
fn empty_app_key_is_a_problem() {
    the_problem(&[("APP_KEY", "")], "APP_KEY");
}

#[test]
fn debug_mode_is_a_problem() {
    the_problem(&[("APP_DEBUG", "true")], "APP_DEBUG");
}

#[test]
fn the_example_database_password_is_a_problem() {
    the_problem(
        &[("DATABASE_URL", "postgres://postgres:password@127.0.0.1:1/context9")],
        "DATABASE_URL",
    );
    assert!(problems_with(&[("DATABASE_URL", "postgres://password:generated@127.0.0.1:1/password")]).is_empty());
}

#[test]
fn a_short_admin_token_is_a_problem() {
    the_problem(&[("INGEST_ADMIN_TOKEN", &ADMIN_TOKEN[..31])], "INGEST_ADMIN_TOKEN");
    assert!(problems_with(&[("INGEST_ADMIN_TOKEN", &ADMIN_TOKEN[..32])]).is_empty());
    assert!(problems_with(&[("INGEST_ADMIN_TOKEN", "")]).is_empty());
}

#[test]
fn a_short_metrics_token_is_a_problem() {
    the_problem(&[("METRICS_TOKEN", &METRICS_TOKEN[..31])], "METRICS_TOKEN");
    assert!(problems_with(&[("METRICS_TOKEN", &METRICS_TOKEN[..32])]).is_empty());
    assert!(problems_with(&[("METRICS_TOKEN", "")]).is_empty());
}

#[test]
fn outside_cloud_an_empty_list_is_still_a_problem() {
    let problem = the_problem(&[("TRUSTED_PROXIES", "")], "TRUSTED_PROXIES");

    assert!(problem.contains("Caddy"), "{problem}");
    the_problem(
        &[("LARAVEL_CLOUD", "false"), ("TRUSTED_PROXIES", "")],
        "TRUSTED_PROXIES",
    );
    assert!(problems_with(&[("TRUSTED_PROXIES", ""), ("ONDEMAND_ENABLED", "false")]).is_empty());
}

/// Laravel Cloud's proxy is trusted when the list is empty (`TrustProxies::on_laravel_cloud`).
#[test]
fn cloud_needs_no_trusted_proxies() {
    assert!(problems_with(&[("LARAVEL_CLOUD", "true"), ("TRUSTED_PROXIES", "")]).is_empty());
}

#[test]
fn a_star_is_refused_on_cloud_too() {
    let problem = the_problem(
        &[("LARAVEL_CLOUD", "true"), ("TRUSTED_PROXIES", "*")],
        "TRUSTED_PROXIES",
    );

    assert!(problem.contains("not an address or CIDR"), "{problem}");
    assert!(problem.contains("Laravel Cloud"), "{problem}");
}

#[test]
fn the_cloudflare_fallback_list_is_accepted() {
    let fallback = support::cloud_fallback_proxies();
    let entries: Vec<&str> = fallback.split(',').collect();

    for network in [
        "127.0.0.0/8",
        "::1",
        "10.0.0.0/8",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "fc00::/7",
        "173.245.48.0/20",
        "104.16.0.0/13",
        "2400:cb00::/32",
        "2c0f:f248::/32",
    ] {
        assert!(entries.contains(&network), "{network} is missing from {fallback}");
    }
    assert!(problems_with(&[("LARAVEL_CLOUD", "true"), ("TRUSTED_PROXIES", &fallback)]).is_empty());
}

#[test]
fn a_wildcard_or_malformed_trusted_proxy_is_a_problem() {
    for proxies in ["*", "172.30.0.0/24, *", "caddy", "10.0.0.0/33", "10.0.0.0/", "::1/129"] {
        let problem = the_problem(&[("TRUSTED_PROXIES", proxies)], "TRUSTED_PROXIES");
        assert!(problem.contains("not an address or CIDR"), "{proxies}: {problem}");
    }
    assert!(problems_with(&[("TRUSTED_PROXIES", "172.30.0.2, 10.0.0.0/8, 2001:db8::/48, ::1")]).is_empty());
}

#[test]
fn an_insecure_session_cookie_is_a_problem() {
    the_problem(&[("SESSION_SECURE_COOKIE", "false")], "SESSION_SECURE_COOKIE");
    assert!(problems_with(&[("SESSION_SECURE_COOKIE", "true")]).is_empty());
}

#[test]
fn a_session_cookie_scripts_can_read_is_a_problem() {
    the_problem(&[("SESSION_HTTP_ONLY", "false")], "SESSION_HTTP_ONLY");
    assert!(problems_with(&[("SESSION_HTTP_ONLY", "true")]).is_empty());
}

#[test]
fn a_session_cookie_sent_cross_site_is_a_problem() {
    the_problem(&[("SESSION_SAME_SITE", "none")], "SESSION_SAME_SITE");
    for same_site in ["lax", "strict"] {
        assert!(
            problems_with(&[("SESSION_SAME_SITE", same_site)]).is_empty(),
            "{same_site}"
        );
    }
}

/// A new API key waits in the session for one redirect.
#[test]
fn unencrypted_sessions_on_the_server_are_a_problem() {
    for driver in ["database", "file"] {
        the_problem(&[("SESSION_DRIVER", driver)], "SESSION_ENCRYPT");
        assert!(problems_with(&[("SESSION_DRIVER", driver), ("SESSION_ENCRYPT", "true")]).is_empty());
    }
    assert!(problems_with(&[("SESSION_DRIVER", "cookie"), ("SESSION_ENCRYPT", "false")]).is_empty());
}

#[test]
fn a_plain_http_app_url_is_a_problem() {
    the_problem(&[("APP_URL", "http://context9.example.com")], "APP_URL");
}

#[test]
fn a_remote_embeddings_server_without_a_key_is_a_problem() {
    for (url, query_url) in [
        ("https://openrouter.ai/api/v1", ""),
        ("http://127.0.0.1:11434/v1", "https://openrouter.ai/api/v1"),
    ] {
        let problem = the_problem(
            &[("EMBEDDINGS_URL", url), ("EMBEDDINGS_QUERY_URL", query_url)],
            "EMBEDDINGS_API_KEY",
        );
        assert!(problem.contains("https://"), "{problem}");
    }
    assert!(
        problems_with(&[
            ("EMBEDDINGS_URL", "https://openrouter.ai/api/v1"),
            ("EMBEDDINGS_API_KEY", "sk-or-v1-secret")
        ])
        .is_empty()
    );
    assert!(problems_with(&[("EMBEDDINGS_URL", "http://ollama:11434/v1")]).is_empty());
}

#[test]
fn a_task_prefix_that_does_not_end_in_a_space_is_a_problem() {
    the_problem(
        &[("EMBEDDINGS_QUERY_PREFIX", "search_query:")],
        "EMBEDDINGS_QUERY_PREFIX",
    );
    the_problem(
        &[("EMBEDDINGS_DOCUMENT_PREFIX", "search_document:")],
        "EMBEDDINGS_DOCUMENT_PREFIX",
    );
    assert!(
        problems_with(&[
            ("EMBEDDINGS_QUERY_PREFIX", "search_query: "),
            ("EMBEDDINGS_DOCUMENT_PREFIX", "Instruct: find the answer\nQuery:\n"),
        ])
        .is_empty()
    );
}

#[test]
fn requested_dimensions_other_than_the_stored_ones_are_a_problem() {
    let problem = the_problem(
        &[("EMBEDDINGS_REQUEST_DIMENSIONS", "1024")],
        "EMBEDDINGS_REQUEST_DIMENSIONS",
    );

    assert!(problem.contains("`EMBEDDINGS_DIMENSIONS`"), "{problem}");
    assert!(
        problems_with(&[
            ("EMBEDDINGS_REQUEST_DIMENSIONS", "1024"),
            ("EMBEDDINGS_DIMENSIONS", "1024")
        ])
        .is_empty()
    );
    assert!(
        problems_with(&[
            ("EMBEDDINGS_REQUEST_DIMENSIONS", "0"),
            ("EMBEDDINGS_DIMENSIONS", "1024")
        ])
        .is_empty()
    );
}

/// Sign-in needs both values; `config:check` says so, but no process refuses to start over it, as
/// the OAuth app is made after the first deploy.
#[laravel::test]
async fn config_check_wants_the_oauth_values(app: Application) {
    app.command("config:check")
        .await
        .assert_failed()
        .assert_output_contains("`GITHUB_CLIENT_ID`");
    assert!(production::refusal(production_app(&[]).config(), &["serve"]).is_empty());

    let both = [("GITHUB_CLIENT_ID", "id"), ("GITHUB_CLIENT_SECRET", "secret")];
    assert!(production::unfinished(production_app(&both).config()).is_empty());
    assert_eq!(production::unfinished(production_app(&both[..1]).config()).len(), 1);
}

#[test]
fn development_is_never_blocked() {
    for environment in ["local", "testing"] {
        let app = production_app(&[
            ("APP_ENV", environment),
            ("APP_KEY", ""),
            ("APP_DEBUG", "true"),
            ("GITHUB_TOKEN", ""),
            ("TRUSTED_PROXIES", "*"),
            ("APP_URL", "http://localhost:8000"),
        ]);

        assert_eq!(production::problems(app.config()).len(), 5, "{environment}");
        for arguments in [&[][..], &["serve"], &["queue:work"], &["schedule:work"]] {
            assert!(
                production::refusal(app.config(), arguments).is_empty(),
                "{environment}: {arguments:?}"
            );
        }
    }
}

#[test]
fn only_the_server_the_worker_and_the_scheduler_are_refused() {
    let app = production_app(&[("GITHUB_TOKEN", "")]);
    let refused = |arguments: &[&str]| !production::refusal(app.config(), arguments).is_empty();

    for arguments in [
        &[][..],
        &["serve"],
        &["-v"],
        &["-q", "serve"],
        &["queue:work", "--queue=indexing,default"],
        &["schedule:work"],
        &["schedule:run"],
    ] {
        assert!(refused(arguments), "{arguments:?}");
    }
    for arguments in [
        &["config:check"][..],
        &["migrate", "--force"],
        &["-v", "key:generate", "--show"],
    ] {
        assert!(!refused(arguments), "{arguments:?}");
    }
}

#[test]
fn the_token_is_never_printed() {
    let app = production_app(&[
        ("INGEST_ADMIN_TOKEN", "short-admin-secret"),
        ("ALERT_WEBHOOK_URL", "https://ntfy.example.com/secret-topic"),
        ("TRUSTED_PROXIES", ""),
        ("APP_DEBUG", "true"),
    ]);
    let config = app.config();
    let printed = format!(
        "{:?} {:?} {:?} {:?}",
        production::problems(config),
        config.section::<OnDemand>(),
        config.section::<Production>(),
        config.section::<Ingest>(),
    );

    assert_eq!(production::problems(config).len(), 3, "{printed}");
    for secret in [GITHUB_TOKEN, "short-admin-secret", METRICS_TOKEN, "secret-topic"] {
        assert!(!printed.contains(secret), "{secret} in {printed}");
    }
}

#[test]
fn the_section_reads_the_production_variables() {
    let app = production_app(&[
        ("OPERATOR_GITHUB_IDS", "123, 456"),
        ("ALERT_WEBHOOK_URL", "https://ntfy.example.com/topic"),
    ]);
    let production = app.config().section::<Production>();

    assert_eq!(production.trusted_proxies, ["172.30.0.0/24"]);
    assert_eq!(production.operator_github_ids, ["123", "456"]);
    assert_eq!(production.metrics_token, METRICS_TOKEN);
    assert_eq!(production.alert_webhook_url, "https://ntfy.example.com/topic");
}

fn unsafe_testing_app() -> Application {
    app::testing::configure()
        .with_envs([("ONDEMAND_ENABLED", "true"), ("GITHUB_TOKEN", "")])
        .create()
}

#[laravel::test(app = unsafe_testing_app)]
async fn config_check_lists_every_problem_and_fails(app: Application) {
    app.command("config:check")
        .await
        .assert_failed()
        .assert_output_contains("`GITHUB_TOKEN`")
        .assert_output_contains("`APP_DEBUG`");
}

/// Runs the built server binary with only `env`, from a directory without a `.env`.
fn server_binary(arguments: &[&str], env: &[(&str, &str)]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_context9-server"))
        .args(arguments)
        .env_clear()
        .envs(env.iter().copied())
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the server binary starts");
    let started = Instant::now();
    while child.try_wait().expect("the binary can be waited on").is_none() {
        if started.elapsed() > Duration::from_secs(20) {
            child.kill().expect("the binary can be stopped");
            panic!(
                "`context9-server {}` kept running instead of refusing to start",
                arguments.join(" ")
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().expect("the binary's output")
}

#[test]
fn an_unsafe_production_environment_stops_the_server_the_worker_and_the_scheduler() {
    let env = [
        ("APP_ENV", "production"),
        ("ONDEMAND_ENABLED", "true"),
        ("GITHUB_TOKEN", ""),
        ("DATABASE_URL", "postgres://context9:unused@127.0.0.1:1/context9"),
        // Where a server the gate let through would listen until the timeout stops it.
        ("SERVER_HOST", "127.0.0.1"),
        ("SERVER_PORT", "0"),
    ];

    for arguments in [&[][..], &["queue:work"], &["schedule:work"]] {
        let output = server_binary(arguments, &env);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{arguments:?}: {stderr}");
        assert!(stderr.contains("`GITHUB_TOKEN`"), "{arguments:?}: {stderr}");
    }

    let check = server_binary(&["config:check"], &env);
    let stdout = String::from_utf8_lossy(&check.stdout);
    assert_eq!(check.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("`GITHUB_TOKEN`"), "{stdout}");
}
