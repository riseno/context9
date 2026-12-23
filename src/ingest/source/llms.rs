//! An `llms.txt` index and the pages on its host that it links to.

use std::collections::HashSet;

use context9_parser::{Format, llms_summary, markdown_links};
use laravel::http::client::reqwest::Url;

use crate::ingest::source::Fetch;
use crate::ingest::source::pages::{Budget, PageStore};
use crate::models::Library;

pub async fn fetch_llms(library: &Library) -> laravel::Result<Fetch> {
    let mut store = PageStore::new(Budget::from_config())?;
    let index = store.fetch_first(&library.repo_url).await?;
    store.save(&index, Format::Llms)?;
    let text = String::from_utf8_lossy(&index.body).into_owned();

    let mut unsupported = 0;
    for link in same_host_links(&index.url, &text) {
        let Some(page) = store.get(link.as_str()).await else {
            continue;
        };
        match page_format(page.content_type.as_deref()) {
            Some(format) => store.save(&page, format)?,
            None => unsupported += 1,
        }
    }
    if unsupported > 0 {
        store.warn(format!(
            "{unsupported} linked page(s) are neither Markdown, text nor HTML; skipped"
        ));
    }

    let (checkout, files, warnings) = store.finish();
    let (title, description) = llms_summary(&text);
    Ok(Fetch {
        checkout,
        files,
        title,
        description,
        license: None,
        config: None,
        warnings,
    })
}

/// The http(s) links on the index's host, without fragments, each once, the index left out.
fn same_host_links(index: &Url, text: &str) -> Vec<Url> {
    let mut seen = HashSet::from([without_fragment(index.clone())]);
    markdown_links(text)
        .iter()
        .filter_map(|link| index.join(link).ok())
        .map(without_fragment)
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str() == index.host_str())
        .filter(|url| seen.insert(url.clone()))
        .collect()
}

fn without_fragment(mut url: Url) -> Url {
    url.set_fragment(None);
    url
}

fn page_format(content_type: Option<&str>) -> Option<Format> {
    let mime = content_type?.split(';').next()?.trim().to_ascii_lowercase();
    match mime.as_str() {
        "text/markdown" | "text/x-markdown" | "text/plain" => Some(Format::Md),
        "text/html" => Some(Format::Html),
        _ => None,
    }
}
