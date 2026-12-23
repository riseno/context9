use std::fmt;
use std::str::FromStr;

/// `/org/project`, optionally with a version: `/org/project/v1.2` or `/org/project@v1.2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryId {
    pub org: String,
    pub project: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Invalid library ID \"{0}\". Use the form /owner/repo or /owner/repo/version.")]
pub struct LibraryIdError(pub String);

impl LibraryId {
    /// `/org/project`, the stored slug.
    pub fn slug(&self) -> String {
        format!("/{}/{}", self.org, self.project)
    }
}

impl FromStr for LibraryId {
    type Err = LibraryIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || LibraryIdError(text.to_owned());
        let rest = text.strip_prefix('/').ok_or_else(invalid)?;
        let (path, at_version) = match rest.split_once('@') {
            Some((path, version)) => (path, Some(version)),
            None => (rest, None),
        };
        // A version may itself contain slashes, like a `release/1.x` branch.
        let mut parts = path.splitn(3, '/');
        let (org, project, path_version) = (parts.next(), parts.next(), parts.next());
        let version = match (path_version, at_version) {
            (Some(_), Some(_)) => return Err(invalid()),
            (version, None) | (None, version) => version,
        };
        match (org, project) {
            (Some(org), Some(project))
                if !org.is_empty() && !project.is_empty() && version.is_none_or(|version| !version.is_empty()) =>
            {
                Ok(Self {
                    org: org.to_lowercase(),
                    project: project.to_lowercase(),
                    version: version.map(str::to_owned),
                })
            }
            _ => Err(invalid()),
        }
    }
}

impl fmt::Display for LibraryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.slug())?;
        match &self.version {
            Some(version) => write!(f, "/{version}"),
            None => Ok(()),
        }
    }
}
