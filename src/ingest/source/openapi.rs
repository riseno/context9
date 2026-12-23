//! An OpenAPI 3.x spec, one document.

use context9_parser::{Format, openapi_info};
use laravel::workflow;

use crate::config::ingest::Ingest;
use crate::ingest::source::Fetch;
use crate::ingest::source::pages::{Budget, PageStore};
use crate::models::Library;

pub async fn fetch_openapi(library: &Library) -> laravel::Result<Fetch> {
    let budget = Budget {
        max_page_bytes: Ingest::current().max_spec_bytes,
        ..Budget::from_config()
    };
    let mut store = PageStore::new(budget)?;
    let spec = store.fetch_first(&library.repo_url).await?;
    let info = openapi_info(&String::from_utf8_lossy(&spec.body))
        .map_err(|problem| workflow::fatal(laravel::Error::msg(problem)))?;
    store.save(&spec, Format::Openapi)?;
    let (checkout, files, warnings) = store.finish();
    Ok(Fetch {
        checkout,
        files,
        title: Some(info.title).filter(|title| !title.trim().is_empty()),
        description: info
            .description
            .map(|description| description.chars().take(500).collect()),
        license: None,
        config: None,
        warnings,
    })
}
