//! `catalogue:report`: what keeping the catalogue current cost on a day.

use laravel::console::{Console, command};
use laravel::time::civil::Date;

use crate::catalogue::report;

/// Show a day's counts of remote checks, API calls, refresh runs and feed pulls.
#[command("catalogue:report")]
pub async fn catalogue_report(
    /// The day, as YYYY-MM-DD.
    #[arg(long)]
    day: Date,
    /// A day to compare with, as YYYY-MM-DD.
    #[arg(long)]
    vs: Option<Date>,
    console: &mut Console,
) -> laravel::Result<()> {
    let rows = report::rows(day, vs).await?;
    let day = day.to_string();
    match vs {
        Some(vs) => console.table(["counter", &day, &vs.to_string(), "ratio"], rows),
        None => console.table(
            ["counter", &day],
            rows.into_iter().map(|[name, count, ..]| [name, count]),
        ),
    }
    Ok(())
}
