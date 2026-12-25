use laravel::console::{Console, command};

use crate::config::production;
use crate::observability::{alerts, backup, ops};

/// List what makes the environment unsafe to host; exits 1 while anything is listed.
#[command("config:check")]
pub async fn check(console: &mut Console) -> u8 {
    let config = laravel::config();
    let mut problems = production::problems(&config);
    problems.extend(production::unfinished(&config));
    for problem in &problems {
        console.line(problem);
    }
    if problems.is_empty() {
        console.success("Nothing found that makes this environment unsafe to host.");
        return 0;
    }
    1
}

/// List each alert that holds, and post it to `ALERT_WEBHOOK_URL` unless it was in the last 6
/// hours; exits 1 when a post failed.
#[command("alerts:check")]
pub async fn check_alerts(console: &mut Console) -> laravel::Result<u8> {
    let mut failed = false;
    for alert in alerts::evaluate(&ops::snapshot().await?) {
        console.line(format!("{}: {}", alert.rule(), alert.text()));
        if let Err(error) = alerts::notify(alert).await {
            tracing::warn!(alert = alert.rule(), %error, "the alert was not posted");
            failed = true;
        }
    }
    Ok(u8::from(failed))
}

/// Put an encrypted dump of the database in the `BACKUP_S3_*` bucket; does nothing unless
/// `BACKUP_S3_ENDPOINT` is set. A failure is alerted once and exits 1.
#[command("backup:run")]
pub async fn run_backup(console: &mut Console) -> u8 {
    match backup::run().await {
        Ok(Some(line)) => console.success(line),
        Ok(None) => console.line("`BACKUP_S3_ENDPOINT` is not set: no backup made."),
        Err(_) => return 1,
    }
    0
}
