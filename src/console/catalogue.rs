//! `catalogue:report`: what keeping the catalogue current cost on a day. `catalogue:packages`: maps
//! the seed list's packages to the libraries that ship them. `catalogue:discover`: finds the popular
//! libraries the catalogue lacks. `catalogue:drain`: queues them. `catalogue:feeds`: pulls the
//! registries' release feeds.

use std::collections::BTreeMap;

use laravel::console::{Console, command};
use laravel::time::civil::Date;

use super::seed::{list_file, load};
use crate::catalogue::{packages, report};
use crate::config::catalogue::Catalogue;
use crate::feeds;
use crate::ingest::register;
use crate::models::Library;
use crate::seed::discover;

/// Show a day's counts of remote checks, API calls, refresh runs and feed pulls, and what the last
/// discovery did.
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
    if let Some((at, last)) = discover::last_report().await? {
        console.line(format!("Last discovery, {at}:"));
        print_discovery(console, &last, false);
    }
    Ok(())
}

/// Record which library ships each package the seed list names, for every entry that is a library.
#[command("catalogue:packages")]
pub async fn catalogue_packages(
    /// The seed list (default: `SEED_FILE`, else the committed list this build holds).
    #[arg(long)]
    file: Option<String>,
    /// Print what would be added and change nothing.
    #[arg(long = "dry-run")]
    dry_run: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let mut added = 0;
    for entry in load(list_file(file).as_deref())? {
        let slug = register::parse_repo(&entry.repo)
            .map_err(|error| laravel::Error::msg(error.to_string()))?
            .slug;
        let Some(library) = Library::first_where(Library::slug.eq(&slug)).await? else {
            continue;
        };
        for package in &entry.registries {
            let (registry, name) = (package.registry.key(), &package.name);
            let new = match dry_run {
                true => !packages::recorded(library.id, registry, name).await?,
                false => packages::add(library.id, registry, name).await?,
            };
            added += u64::from(new);
        }
    }
    let verb = if dry_run { "would be added" } else { "added" };
    console.line(format!("{added} {verb}."));
    Ok(())
}

/// Find popular libraries the catalogue lacks, for `catalogue:drain` to queue.
#[command("catalogue:discover")]
pub async fn catalogue_discover(
    /// Read the first pages of each ranking and change nothing.
    #[arg(long = "dry-run")]
    dry_run: bool,
    /// Only this registry's ranking.
    #[arg(long)]
    registry: Option<String>,
    console: &mut Console,
) -> laravel::Result<()> {
    let report = discover::run(registry.as_deref(), dry_run).await?;
    print_discovery(console, &report, dry_run);
    Ok(())
}

fn print_discovery(console: &mut Console, report: &discover::Report, dry_run: bool) {
    let verb = if dry_run { "would add" } else { "added" };
    for repo in &report.added {
        console.line(format!("{verb} {repo}"));
    }
    let mut reasons = BTreeMap::<&str, usize>::new();
    for (_, reason) in &report.skipped {
        // A rename names its repository, which would give each its own line.
        let reason = match reason.as_str() {
            reason if reason.starts_with(discover::RENAMED) => "renamed",
            reason if reason.starts_with(discover::REGISTERED) => "already registered",
            reason => reason,
        };
        *reasons.entry(reason).or_default() += 1;
    }
    for (reason, count) in reasons {
        console.line(format!("skipped, {reason}: {count}"));
    }
    console.line(format!(
        "{} {verb}, {} skipped. Tokens in seven days: {} of {}.",
        report.added.len(),
        report.skipped.len(),
        report.tokens_week,
        report.tokens_budget
    ));
    if let Some(reason) = &report.stopped {
        console.line(format!("Not queueing: {reason}"));
    }
    if !report.short_rankings.is_empty() {
        let short = report.short_rankings.join(", ");
        console.line(format!("Short ranking, so nothing marked quiet: {short}"));
    }
    if let Some(reason) = &report.unmarked {
        console.line(format!("Nothing marked quiet: {reason}"));
    }
}

/// Queue found libraries while there is room in flight and every guard passes.
#[command("catalogue:drain")]
pub async fn catalogue_drain(
    /// Print what would be queued and change nothing.
    #[arg(long = "dry-run")]
    dry_run: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let run = discover::drain(dry_run).await?;
    let verb = if dry_run { "would queue" } else { "queued" };
    for repo in &run.queued {
        console.line(format!("{verb} {repo}"));
    }
    console.line(format!("{} {verb}, {} waiting.", run.queued.len(), run.waiting));
    if let Some(reason) = run.stopped {
        console.line(format!("Not queueing: {reason}"));
    }
    Ok(())
}

/// Pull the registries' release feeds and check the libraries that released.
#[command("catalogue:feeds")]
pub async fn catalogue_feeds(
    /// Pull and match, and change nothing; works while `CATALOGUE_FEEDS` is off.
    #[arg(long = "dry-run")]
    dry_run: bool,
    /// Only this registry's feed.
    #[arg(long)]
    feed: Option<String>,
    console: &mut Console,
) -> laravel::Result<()> {
    let outcomes = match &feed {
        Some(name) => {
            let only = feeds::named(name).ok_or_else(|| laravel::Error::msg(format!("no feed `{name}`")))?;
            feeds::run_each(&[only], dry_run).await?
        }
        None => feeds::run_all(dry_run).await?,
    };
    if outcomes.is_empty() {
        console.line(match Catalogue::current().feeds || dry_run {
            true => "Nothing pulled: waiting after a failure.",
            false => "CATALOGUE_FEEDS is off; --dry-run shows what would match.",
        });
        return Ok(());
    }
    let mut rows = Vec::new();
    let mut failed = Vec::new();
    for (name, outcome) in outcomes {
        match outcome {
            Ok(run) => {
                let counts = [run.events, run.matched, run.checked, run.started];
                let [events, matched, checked, started] = counts.map(|count| count.to_string());
                rows.push([name, events, matched, checked, started]);
            }
            Err(error) => failed.push(format!("{name}: {error}")),
        }
    }
    console.table(["feed", "events", "matched", "checked", "started"], rows);
    match failed.is_empty() {
        true => Ok(()),
        false => Err(laravel::Error::msg(failed.join("; "))),
    }
}
