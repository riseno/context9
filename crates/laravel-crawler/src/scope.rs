//! Which URLs a crawl visits.

use url::Url;

/// Never documentation pages.
const ASSET_EXTENSIONS: [&str; 44] = [
    "png", "jpg", "jpeg", "gif", "svg", "webp", "avif", "ico", "bmp", "pdf", "zip", "gz", "tgz", "bz2", "xz", "7z",
    "rar", "tar", "dmg", "exe", "msi", "deb", "rpm", "jar", "js", "mjs", "cjs", "css", "map", "woff", "woff2", "ttf",
    "otf", "eot", "mp3", "mp4", "wav", "ogg", "webm", "mov", "json", "xml", "wasm", "csv",
];

/// The start URL's origin and directory.
pub struct Scope {
    start: Url,
    /// The start URL's path up to its last `/`.
    prefix: String,
}

impl Scope {
    pub fn new(start: &Url) -> Scope {
        let path = start.path();
        Scope {
            start: start.clone(),
            prefix: path[..=path.rfind('/').unwrap_or(0)].to_owned(),
        }
    }

    /// Same scheme, host and port as the start; a path in the start's directory; no query; not
    /// an image, archive, script or other asset.
    pub fn admits(&self, url: &Url) -> bool {
        let path = url.path();
        let extension = path
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.'))
            .map(|(_, extension)| extension.to_ascii_lowercase());
        url.origin() == self.start.origin()
            && url.query().is_none()
            && (path.starts_with(&self.prefix) || path == self.prefix.trim_end_matches('/'))
            && !extension.is_some_and(|extension| ASSET_EXTENSIONS.contains(&extension.as_str()))
    }
}

/// `href` resolved against `base`, without its fragment; `None` unless it is http or https.
pub fn normalize(base: &Url, href: &str) -> Option<Url> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    let mut url = base.join(href).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}
