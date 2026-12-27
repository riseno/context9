use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A question an agent would ask while coding, and the documentation sections that answer it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// `<library-name>-<topic>-<n>`.
    pub id: String,
    /// The library ID: the question file's, or the question's own in a file naming none.
    #[serde(default)]
    pub library: String,
    pub query: String,
    pub kind: Kind,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    pub expect: Vec<Expected>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Howto,
    Api,
    Concept,
    Troubleshoot,
    /// Answered by a changelog or release notes.
    Version,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Howto => "howto",
            Kind::Api => "api",
            Kind::Concept => "concept",
            Kind::Troubleshoot => "troubleshoot",
            Kind::Version => "version",
        }
    }
}

/// A section that answers a question: a snippet whose `source_file` is `path` and, when `heading`
/// is given, whose title contains it, case aside.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Expected {
    pub path: String,
    #[serde(default)]
    pub heading: Option<String>,
}

impl Expected {
    pub fn is_met_by(&self, source_file: &str, title: &str) -> bool {
        source_file == self.path
            && self
                .heading
                .as_ref()
                .is_none_or(|heading| title.to_lowercase().contains(&heading.to_lowercase()))
    }
}

/// Tuning chooses on one split and must hold on the other, so it never fits the questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Split {
    Tune,
    Holdout,
}

impl Split {
    pub fn as_str(self) -> &'static str {
        match self {
            Split::Tune => "tune",
            Split::Holdout => "holdout",
        }
    }
}

/// `Holdout` for about one question in five: the first byte of the id's SHA-256 is a multiple of 5.
pub fn split(id: &str) -> Split {
    match Sha256::digest(id.as_bytes())[0] % 5 {
        0 => Split::Holdout,
        _ => Split::Tune,
    }
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    library: String,
    questions: Vec<Question>,
}

/// Every `*.json` question file in `dir`, in file name order; an id used twice is an error.
pub fn load(dir: &Path) -> laravel::Result<Vec<Question>> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .collect();
    paths.sort();
    let mut questions = Vec::new();
    let mut ids = HashSet::new();
    for path in paths {
        let file: File = serde_json::from_slice(&std::fs::read(&path)?)
            .map_err(|error| laravel::Error::msg(format!("{}: {error}", path.display())))?;
        for mut question in file.questions {
            if !ids.insert(question.id.clone()) {
                return Err(laravel::Error::msg(format!(
                    "question id {} is used twice",
                    question.id
                )));
            }
            if !file.library.is_empty() {
                question.library.clone_from(&file.library);
            }
            questions.push(question);
        }
    }
    Ok(questions)
}
