use crate::{ParseOptions, ParsedDoc, parse_markdown};

/// The kinds of documents the parser reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Md,
    /// An `llms.txt` index, which is Markdown; never inferred from a path.
    Llms,
}

impl Format {
    /// The format a file's extension names, case-insensitively.
    pub fn from_path(path: &str) -> Option<Format> {
        let (_, extension) = path.rsplit_once('.')?;
        match extension.to_ascii_lowercase().as_str() {
            "md" | "markdown" => Some(Format::Md),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Format::Md => "md",
            Format::Llms => "llms",
        }
    }
}

/// Parses `source` as `format`; every snippet comes out capped by [`crate::cap_snippets`].
pub fn parse(format: Format, _path: &str, source: &str, options: &ParseOptions) -> ParsedDoc {
    match format {
        Format::Md | Format::Llms => parse_markdown(source, options),
    }
}
