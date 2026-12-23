//! A repository's example source files, each one code snippet.

use crate::{ParsedDoc, Snippet, SnippetKind, cap_snippets};

pub fn parse_example(path: &str, source: &str) -> ParsedDoc {
    let title = format!("Example: {path}");
    // Postgres text cannot hold NUL.
    let code = source.replace('\0', "\u{FFFD}").trim_end().to_owned();
    let snippets = match code.trim().is_empty() {
        true => Vec::new(),
        false => vec![Snippet {
            kind: SnippetKind::Code,
            title: title.clone(),
            description: "Example file from the repository".to_owned(),
            language: example_language(path).map(str::to_owned),
            code: Some(code.clone()),
            content: code,
            token_count: 0,
            anchor: None,
        }],
    };
    cap_snippets(ParsedDoc {
        title: Some(title),
        snippets,
    })
}

/// The fence language of a source file the fallback indexes as an example.
pub fn example_language(path: &str) -> Option<&'static str> {
    let (_, extension) = path.rsplit('/').next()?.rsplit_once('.')?;
    Some(match extension.to_ascii_lowercase().as_str() {
        "rs" => "rust",
        "py" => "python",
        "js" | "jsx" => "javascript",
        "ts" | "tsx" => "typescript",
        "go" => "go",
        "rb" => "ruby",
        "php" => "php",
        "java" => "java",
        "kt" => "kotlin",
        "swift" => "swift",
        "c" => "c",
        "cc" | "cpp" => "cpp",
        "cs" => "csharp",
        "sh" => "bash",
        "ex" => "elixir",
        "scala" => "scala",
        "dart" => "dart",
        "lua" => "lua",
        _ => return None,
    })
}
