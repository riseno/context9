//! Which libraries ship a registry's package, so that a feed naming the package finds them.

use std::borrow::Cow;

use laravel::db;

use crate::models::{Library, LibraryPackage, LibraryState, Takedown};

/// PEP 503: lowercase, each run of `-`, `_` and `.` one `-`. PyPI takes any spelling of a name, so
/// its packages are stored and looked up as this.
pub fn pypi_name(name: &str) -> String {
    let mut normalised = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '-' | '_' | '.' if normalised.ends_with('-') => {}
            '-' | '_' | '.' => normalised.push('-'),
            _ => normalised.push(c.to_ascii_lowercase()),
        }
    }
    normalised
}

/// The name as `library_packages` holds it.
pub(crate) fn stored<'a>(registry: &str, name: &'a str) -> Cow<'a, str> {
    match registry {
        "pypi" => pypi_name(name).into(),
        _ => name.into(),
    }
}

/// Records that the library ships the package; a no-op when it is recorded already.
pub async fn record(library_id: u64, registry: &str, name: &str) -> laravel::Result<()> {
    add(library_id, registry, name).await?;
    Ok(())
}

/// [`record`], and whether the row is new.
pub(crate) async fn add(library_id: u64, registry: &str, name: &str) -> laravel::Result<bool> {
    let name = stored(registry, name).into_owned();
    let inserted = db::query!(
        "INSERT INTO library_packages (library_id, registry, name) VALUES ({library_id}, {registry}, {name})
         ON CONFLICT (registry, name, library_id) DO NOTHING"
    )
    .insert()
    .await?;
    Ok(inserted.rows_affected() > 0)
}

pub(crate) async fn recorded(library_id: u64, registry: &str, name: &str) -> laravel::Result<bool> {
    let name = stored(registry, name).into_owned();
    LibraryPackage::query()
        .filter(
            LibraryPackage::library_id.eq(library_id)
                & LibraryPackage::registry.eq(registry)
                & LibraryPackage::name.eq(name),
        )
        .exists()
        .await
}

/// The active libraries that ship the package, none that a takedown covers.
pub async fn libraries_for(registry: &str, name: &str) -> laravel::Result<Vec<Library>> {
    // Postgres refuses the byte, and no stored name holds it.
    if name.contains('\0') {
        return Ok(Vec::new());
    }
    let ids: Vec<u64> = LibraryPackage::query()
        .filter(LibraryPackage::registry.eq(registry) & LibraryPackage::name.eq(stored(registry, name).into_owned()))
        .get()
        .await?
        .into_iter()
        .map(|package| package.library_id)
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let libraries = Library::query()
        .filter(Library::id.is_in(ids) & Library::state.eq(LibraryState::Active))
        .order_by(Library::id.asc())
        .get()
        .await?;
    let mut listed = Vec::with_capacity(libraries.len());
    for library in libraries {
        if !Takedown::covers(&library.slug, &library.repo_url).await? {
            listed.push(library);
        }
    }
    Ok(listed)
}
