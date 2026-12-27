use crate::{
    ParseOptions, ParsedDoc, parse_adoc, parse_example, parse_html, parse_ipynb, parse_markdown, parse_mdx,
    parse_openapi, parse_rdoc, parse_rst,
};

/// The kinds of documents the parser reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Md,
    Mdx,
    Ipynb,
    Rst,
    Adoc,
    Rdoc,
    Html,
    /// An `llms.txt` index, which is Markdown; never inferred from a path.
    Llms,
    /// An OpenAPI 3.x spec, JSON or YAML; never inferred from a path.
    Openapi,
    /// A source file indexed whole, for repositories without docs; never inferred from a path.
    Example,
}

impl Format {
    /// The format a file's extension names, case-insensitively.
    pub fn from_path(path: &str) -> Option<Format> {
        let (_, extension) = path.rsplit_once('.')?;
        match extension.to_ascii_lowercase().as_str() {
            "md" | "markdown" => Some(Format::Md),
            "mdx" => Some(Format::Mdx),
            "ipynb" => Some(Format::Ipynb),
            "rst" => Some(Format::Rst),
            "adoc" | "asciidoc" | "asc" => Some(Format::Adoc),
            "rdoc" => Some(Format::Rdoc),
            "html" | "htm" => Some(Format::Html),
            _ => None,
        }
    }

    /// [`Format::from_path`], and reStructuredText for a `.txt` path under one of
    /// `rst_text_roots` (`""` is the whole tree), as Sphinx projects such as Django write their
    /// docs. Files that are never documentation (`requirements*.txt`, `robots.txt`) stay out.
    pub fn from_path_in(path: &str, rst_text_roots: &[String]) -> Option<Format> {
        Format::from_path(path).or_else(|| {
            let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
            let stem = name.strip_suffix(".txt")?;
            let kept_out = ["requirements", "constraints"]
                .iter()
                .any(|prefix| stem.starts_with(prefix))
                || ["robots", "llms", "llms-full", "cmakelists"].contains(&stem);
            let under = |root: &String| {
                root.is_empty()
                    || path
                        .strip_prefix(root.as_str())
                        .is_some_and(|rest| rest.starts_with('/'))
            };
            (!kept_out && rst_text_roots.iter().any(under)).then_some(Format::Rst)
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Format::Md => "md",
            Format::Mdx => "mdx",
            Format::Ipynb => "ipynb",
            Format::Rst => "rst",
            Format::Adoc => "adoc",
            Format::Rdoc => "rdoc",
            Format::Html => "html",
            Format::Llms => "llms",
            Format::Openapi => "openapi",
            Format::Example => "example",
        }
    }
}

/// Parses `source` as `format`; every snippet comes out capped by [`crate::cap_snippets`].
pub fn parse(format: Format, path: &str, source: &str, options: &ParseOptions) -> ParsedDoc {
    match format {
        Format::Md | Format::Llms => parse_markdown(source, options),
        Format::Mdx => parse_mdx(source, options),
        Format::Ipynb => parse_ipynb(source, options),
        Format::Rst => parse_rst(source, options),
        Format::Adoc => parse_adoc(source, options),
        Format::Rdoc => parse_rdoc(source, options),
        Format::Html => parse_html(source, options),
        Format::Openapi => parse_openapi(source, options),
        Format::Example => parse_example(path, source),
    }
}
