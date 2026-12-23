//! Sitemaps and sitemap indexes, read by scanning for `<loc>` elements.

const MAX_ENTRIES: usize = 50_000;

#[derive(Debug, Default, PartialEq)]
pub struct Sitemap {
    /// Pages, from a `<urlset>`.
    pub urls: Vec<String>,
    /// Further sitemaps, from a `<sitemapindex>`.
    pub sitemaps: Vec<String>,
}

/// Every `<loc>` in `xml`, at most 50,000, with `&amp;` the only entity decoded.
pub fn parse_sitemap(xml: &str) -> Sitemap {
    let index = xml.contains("<sitemapindex");
    let mut locations = Vec::new();
    let mut rest = xml;
    while locations.len() < MAX_ENTRIES
        && let Some(start) = rest.find("<loc>")
    {
        rest = &rest[start + "<loc>".len()..];
        let Some(end) = rest.find("</loc>") else {
            break;
        };
        let location = rest[..end].trim().replace("&amp;", "&");
        if !location.is_empty() {
            locations.push(location);
        }
        rest = &rest[end..];
    }
    if index {
        Sitemap {
            urls: Vec::new(),
            sitemaps: locations,
        }
    } else {
        Sitemap {
            urls: locations,
            sitemaps: Vec::new(),
        }
    }
}
