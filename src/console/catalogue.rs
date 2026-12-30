//! `catalogue:report`: what keeping the catalogue current cost on a day. `catalogue:packages`: maps
//! the seed list's packages to the libraries that ship them.

use laravel::console::{Console, command};
use laravel::time::civil::Date;

use super::seed::{list_file, load};
use crate::catalogue::{packages, report};
use crate::ingest::register;
use crate::models::Library;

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
