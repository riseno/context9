mod support;

use app::config::backup::Backup;
use app::config::production;
use laravel::http::client::{self, HttpFake, Request};
use laravel::process::{self, Invocation};
use laravel::testing::prelude::*;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const WEBHOOK: &str = "https://alerts.example/hooks/webhook-secret-path";
const ACCESS_KEY_ID: &str = "AKIAEXAMPLEKEYIDNEVERPRINTED";
const SECRET_KEY: &str = "backup-secret-never-printed-0123456789";

fn backing_up() -> Application {
    app::testing::configure()
        .with_envs([
            ("ALERT_WEBHOOK_URL", WEBHOOK),
            ("BACKUP_S3_ENDPOINT", "https://bucket.example"),
            ("BACKUP_S3_BUCKET", "context9-backups"),
            ("BACKUP_S3_ACCESS_KEY_ID", ACCESS_KEY_ID),
            ("BACKUP_S3_SECRET_ACCESS_KEY", SECRET_KEY),
            ("BACKUP_GPG_PUBLIC_KEY", "-----BEGIN PGP PUBLIC KEY BLOCK-----"),
        ])
        .create()
}

fn without_a_key() -> Application {
    app::testing::configure()
        .with_envs([
            ("BACKUP_S3_ENDPOINT", "https://bucket.example"),
            ("BACKUP_S3_ACCESS_KEY_ID", ACCESS_KEY_ID),
            ("BACKUP_S3_SECRET_ACCESS_KEY", SECRET_KEY),
        ])
        .create()
}

fn alerts_posted(http: &HttpFake) -> Vec<Value> {
    http.sent()
        .iter()
        .filter(|request| request.url() == WEBHOOK)
        .map(Request::data)
        .collect()
}

#[laravel::test]
async fn backup_run_is_a_no_op_unless_configured(app: Application) {
    let processes = process::fake().prevent_stray_processes();

    app.command("backup:run").await.assert_successful();

    processes.assert_nothing_ran();
}

#[laravel::test(app = backing_up)]
async fn backup_run_runs_the_script_with_what_it_needs_and_nothing_else(app: Application) {
    let processes = process::fake().with("*", "backup: context9-20261225T031500Z.dump.gpg, 4096 bytes, 2 s\n");
    let http = client::fake();

    app.command("backup:run").await.assert_successful();

    processes.assert_ran_where(|script| {
        script
            .env("BACKUP_S3_BUCKET")
            .is_some_and(|bucket| bucket == "context9-backups")
            && script.env("DATABASE_URL").is_some()
            && script
                .env("BACKUP_S3_SECRET_ACCESS_KEY")
                .is_some_and(|key| key == SECRET_KEY)
            && !script.inherits_env()
            && script.env("APP_KEY").is_none()
            && script.command().contains("pg_dump")
    });
    assert_eq!(alerts_posted(&http), Vec::<Value>::new());
}

#[laravel::test(app = backing_up)]
async fn a_failing_backup_alerts_once(app: Application) {
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = runs.clone();
    let _processes = process::fake().with("*", move |_: &Invocation| {
        counted.fetch_add(1, Ordering::SeqCst);
        process::result()
            .exit_code(3)
            .error_output(format!("pg_dump: connection to postgres://u:{SECRET_KEY}@db failed\n"))
    });
    let http = client::fake();

    app.command("backup:run").await.assert_failed();
    app.command("backup:run").await.assert_failed();

    assert_eq!(runs.load(Ordering::SeqCst), 2);
    assert_eq!(
        alerts_posted(&http),
        vec![serde_json::json!({
            "alert": "backup_failed",
            "text": "context9: the off-platform backup failed or timed out; the logs have its error.",
            "content": "context9: the off-platform backup failed or timed out; the logs have its error.",
        })]
    );
}

#[laravel::test(app = backing_up)]
async fn a_backup_past_its_timeout_alerts_too(app: Application) {
    let _processes = process::fake().with("*", process::result().timed_out());
    let http = client::fake();

    app.command("backup:run").await.assert_failed();

    assert_eq!(alerts_posted(&http).len(), 1);
}

#[laravel::test(app = backing_up)]
async fn the_backup_settings_never_print_a_secret(app: Application) {
    let debug = format!("{:?}", app.config().section::<Backup>());

    assert!(debug.contains("context9-backups"), "{debug}");
    for secret in [ACCESS_KEY_ID, SECRET_KEY] {
        assert!(!debug.contains(secret), "{debug}");
    }
}

#[laravel::test(app = without_a_key)]
async fn an_endpoint_without_the_rest_is_a_problem_that_names_no_secret(app: Application) {
    let problems = production::problems(app.config());
    let named: Vec<_> = problems.iter().filter(|problem| problem.contains("BACKUP_")).collect();

    assert_eq!(named.len(), 2, "{problems:#?}");
    assert!(named.iter().any(|problem| problem.contains("`BACKUP_S3_BUCKET`")));
    assert!(named.iter().any(|problem| problem.contains("`BACKUP_GPG_PUBLIC_KEY`")));
    for problem in &problems {
        assert!(
            !problem.contains(SECRET_KEY) && !problem.contains(ACCESS_KEY_ID),
            "{problem}"
        );
    }
}

#[test]
fn the_scripts_parse_and_never_trace() {
    for (shell, script) in [("sh", "backup.sh"), ("bash", "restore-drill.sh")] {
        let path = format!("{}/deploy/{script}", env!("CARGO_MANIFEST_DIR"));
        let parsed = std::process::Command::new(shell)
            .args(["-n", &path])
            .status()
            .expect(shell);
        assert!(parsed.success(), "{script} does not parse");
        let text = std::fs::read_to_string(&path).expect(script);
        assert!(
            !text.contains("set -x") && !text.contains("set -o xtrace"),
            "{script} traces"
        );
    }
}
