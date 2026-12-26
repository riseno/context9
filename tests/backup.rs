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

/// The off-platform copy switched off: the endpoint unset, everything else left for turning it on again.
fn switched_off() -> Application {
    app::testing::configure()
        .with_envs([
            ("ALERT_WEBHOOK_URL", WEBHOOK),
            ("BACKUP_S3_ENDPOINT", ""),
            ("BACKUP_S3_BUCKET", "context9-backups"),
            ("BACKUP_S3_ACCESS_KEY_ID", ACCESS_KEY_ID),
            ("BACKUP_S3_SECRET_ACCESS_KEY", SECRET_KEY),
            ("BACKUP_GPG_PUBLIC_KEY", "-----BEGIN PGP PUBLIC KEY BLOCK-----"),
        ])
        .create()
}

#[laravel::test(app = switched_off)]
async fn backup_run_is_a_quiet_no_op_without_the_endpoint(app: Application) {
    let processes = process::fake().prevent_stray_processes();
    let http = client::fake();

    app.command("backup:run").await.assert_successful();

    processes.assert_nothing_ran();
    assert!(alerts_posted(&http).is_empty());
    let problems = production::problems(&laravel::config());
    assert!(
        !problems.iter().any(|problem| problem.contains("BACKUP_")),
        "{problems:?}"
    );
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

/// Runs the real script with stand-ins for `pg_dump`, `gpg` and `curl`: the database password
/// reaches `pg_dump` in its environment, decoded, and never on the command line.
#[test]
fn the_database_password_stays_off_pg_dumps_command_line() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("context9-backup-argv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let seen = dir.join("seen");
    for (tool, script) in [
        (
            "pg_dump",
            "printf 'argv %s\\nPGPASSWORD %s\\n' \"$*\" \"$PGPASSWORD\" > \"$SEEN\"; \
             for last; do [ \"$previous\" = --file ] && : > \"$last\"; previous=$last; done",
        ),
        (
            "gpg",
            "case \"$*\" in *--list-keys*) echo fpr:::::::::ABC:;; *--encrypt*) \
             for last; do [ \"$previous\" = --output ] && out=$last; previous=$last; done; cat \"$last\" > \"$out\";; esac",
        ),
        ("curl", ":"),
    ] {
        let path = dir.join(tool);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect(tool);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect(tool);
    }
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default());

    let ran = std::process::Command::new("sh")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/deploy/backup.sh"))
        .env_clear()
        .env("PATH", path)
        .env("TMPDIR", &dir)
        .env("SEEN", &seen)
        .env(
            "DATABASE_URL",
            "postgres://app:s%40cr%2Ft%25@db.internal:5432/context9?sslmode=require",
        )
        .envs(["BACKUP_S3_ENDPOINT", "BACKUP_S3_BUCKET", "BACKUP_S3_ACCESS_KEY_ID"].map(|name| (name, "x")))
        .envs(["BACKUP_S3_SECRET_ACCESS_KEY", "BACKUP_GPG_PUBLIC_KEY"].map(|name| (name, "x")))
        .output()
        .expect("sh");

    let seen = std::fs::read_to_string(&seen).unwrap_or_default();
    std::fs::remove_dir_all(&dir).expect("removed");
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    assert!(
        seen.contains("postgres://app@db.internal:5432/context9?sslmode=require\n"),
        "{seen}"
    );
    assert!(seen.contains("PGPASSWORD s@cr/t%\n"), "{seen}");
    assert!(!seen.contains("s%40cr"), "{seen}");
}
