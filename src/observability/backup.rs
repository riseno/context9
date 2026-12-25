//! `backup:run`: an encrypted dump of the database in an S3-compatible bucket
//! (`docs/ops/RESTORE-DRILL.md`), by the script in `deploy/backup.sh`.

use laravel::process::{Process, ProcessTimedOut};
use laravel::time::ToSpan;

use crate::config::backup::Backup;
use crate::config::production;
use crate::observability::alerts::{self, Alert};

/// The script is part of the binary, so a worker needs no checkout of the repository.
const SCRIPT: &str = include_str!("../../deploy/backup.sh");

/// How much of a failed script's error output is logged.
const ERROR_TAIL_CHARS: usize = 1000;

/// What the script printed (the object's name, its bytes, the seconds taken), or `None` when
/// `BACKUP_S3_ENDPOINT` is unset. A failure is logged and alerted once, and returned.
pub async fn run() -> laravel::Result<Option<String>> {
    let config = laravel::config();
    let backup = config.section::<Backup>();
    if !backup.enabled() {
        tracing::info!("`BACKUP_S3_ENDPOINT` is not set: no off-platform backup is made");
        return Ok(None);
    }
    let database_url = production::database_url(&config).unwrap_or_default();
    let secrets = [database_url, &backup.access_key_id, &backup.secret_access_key];

    let mut script = Process::shell(SCRIPT)
        .without_inheriting_env()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("DATABASE_URL", database_url)
        .envs(backup.script_env())
        .timeout(i64::try_from(backup.timeout_seconds).unwrap_or(i64::MAX).seconds());
    if let Some(tmp) = std::env::var_os("TMPDIR") {
        script = script.env("TMPDIR", tmp);
    }

    let failure = match script.run().await {
        Ok(result) if result.successful() => return Ok(Some(result.output().trim().to_owned())),
        Ok(result) => format!(
            "exit code {:?}: {}",
            result.exit_code(),
            tail(&scrubbed(&result.error_output(), &secrets))
        ),
        Err(error) if error.is::<ProcessTimedOut>() => format!("killed after {} seconds", backup.timeout_seconds),
        Err(error) => scrubbed(&error.to_string(), &secrets),
    };
    tracing::error!(failure, "the off-platform backup failed");
    if let Err(error) = alerts::notify(Alert::BackupFailed).await {
        tracing::warn!(%error, "the alert was not posted");
    }
    Err(laravel::Error::msg("the off-platform backup failed"))
}

/// `text` with each non-empty secret replaced.
fn scrubbed(text: &str, secrets: &[&str]) -> String {
    secrets
        .iter()
        .filter(|secret| !secret.is_empty())
        .fold(text.to_owned(), |text, secret| text.replace(secret, "[redacted]"))
}

fn tail(text: &str) -> &str {
    let text = text.trim();
    let skip = text.chars().count().saturating_sub(ERROR_TAIL_CHARS);
    text.char_indices().nth(skip).map_or(text, |(at, _)| &text[at..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_never_survives_scrubbing_and_empty_ones_are_skipped() {
        let text = "connection to postgres://u:pw@db failed, key AKIA and pw";

        assert_eq!(
            scrubbed(text, &["postgres://u:pw@db", "", "AKIA", "pw"]),
            "connection to [redacted] failed, key [redacted] and [redacted]"
        );
    }

    #[test]
    fn the_error_tail_is_the_last_thousand_characters() {
        let long = format!("{}{}", "a".repeat(5000), "é".repeat(ERROR_TAIL_CHARS));

        assert_eq!(tail(&long).chars().count(), ERROR_TAIL_CHARS);
        assert!(tail(&long).chars().all(|c| c == 'é'));
        assert_eq!(tail("  short \n"), "short");
    }
}
