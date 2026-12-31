use laravel::db::{self, AssertSqlSafe};
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::LibraryVersion;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum LibraryState {
    Queued,
    Active,
    Disallowed,
    /// Moved by its owner to `redirect_to`.
    Redirect,
}

/// Where a library's documentation comes from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum LibraryKind {
    Git,
    Llmstxt,
    Openapi,
    Website,
}

impl std::str::FromStr for LibraryKind {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        [
            LibraryKind::Git,
            LibraryKind::Llmstxt,
            LibraryKind::Openapi,
            LibraryKind::Website,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == text)
        .ok_or_else(|| "expected git, llmstxt, openapi or website".to_owned())
    }
}

impl LibraryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LibraryKind::Git => "git",
            LibraryKind::Llmstxt => "llmstxt",
            LibraryKind::Openapi => "openapi",
            LibraryKind::Website => "website",
        }
    }
}

/// Who added a library: an operator, or a lookup of a library nobody had added.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum LibraryOrigin {
    Operator,
    OnDemand,
}

/// How a library came to be indexed: added by an operator, or for an agent's lookup, named by a
/// package registry, found by a GitHub search, or asked for by its ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum FoundVia {
    Operator,
    Registry,
    Search,
    Id,
}

#[model]
pub struct Library {
    pub id: u64,
    /// The library ID, lowercase: `/owner/repo` on GitHub, `/{host}/{owner}~{repo}` on other git
    /// hosts, and `/{kind}/{host and path}` for the other kinds.
    pub slug: String,
    #[default]
    pub kind: LibraryKind,
    pub title: String,
    pub description: String,
    pub repo_url: String,
    /// The project's documentation site.
    pub docs_url: Option<String>,
    /// The operator's `library:docs-site` switch: this library's site is crawled whatever
    /// `DOCS_SITE_MAX_PAGES` says.
    #[default]
    pub docs_site_enabled: bool,
    /// What the operator checked of the site's licence, where and when.
    pub docs_site_licence: Option<String>,
    pub default_branch: Option<String>,
    pub license: Option<String>,
    pub stars: Option<i64>,
    pub trust_score: Option<f64>,
    #[default]
    pub state: LibraryState,
    /// The slug a `Redirect` library moved to.
    pub redirect_to: Option<String>,
    #[default]
    pub origin: LibraryOrigin,
    #[default]
    pub found_via: FoundVia,
    /// The library's eval MRR, when the eval asks enough questions of it.
    pub benchmark_score: Option<f64>,
    pub config: Option<serde_json::Value>,
    pub rules: Option<serde_json::Value>,
    pub last_indexed_at: Option<Timestamp>,
    /// When its repository was created on its host; `None` until an index run read it.
    pub repo_created_at: Option<Timestamp>,
    /// Since when discovery has found it no longer popular enough to keep as current.
    pub quiet_since: Option<Timestamp>,
    /// Discoveries in a row that ranked it outside the list.
    #[default]
    pub out_of_list_runs: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many]
    pub versions: HasMany<LibraryVersion>,
}

/// Holds a place: not disallowed or moved, and serving a version or not yet failed (a first run of
/// the default version that failed holds none, unless another version is served). A retry queues
/// the version again, which takes the place back.
const HOLDS_A_PLACE: &str = "libraries.state NOT IN ('disallowed', 'redirect') AND (NOT EXISTS
    (SELECT 1 FROM library_versions v WHERE v.library_id = libraries.id AND v.is_default
     AND v.generation = 0 AND v.state = 'error')
    OR EXISTS
    (SELECT 1 FROM library_versions v WHERE v.library_id = libraries.id AND v.generation > 0))";

impl Library {
    /// The libraries `LIBRARY_CAP` counts: those that hold a place.
    pub async fn counted() -> laravel::Result<u64> {
        Library::query()
            .filter(db::raw!(AssertSqlSafe(HOLDS_A_PLACE)))
            .count()
            .await
    }

    /// The [`counted`](Self::counted) ones that `ONDEMAND_LIBRARY_CAP` counts: added by a lookup,
    /// or a submission queued as one, and never approved by an operator.
    pub async fn counted_on_demand() -> laravel::Result<u64> {
        Library::query()
            .filter(Library::origin.eq(LibraryOrigin::OnDemand))
            .filter(db::raw!(AssertSqlSafe(HOLDS_A_PLACE)))
            .filter(db::raw!(
                "NOT EXISTS (SELECT 1 FROM submissions s
                 WHERE s.library_id = libraries.id AND s.reviewed_at IS NOT NULL)"
            ))
            .count()
            .await
    }
}

#[factory(Library)]
pub struct LibraryFactory;

impl LibraryFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Library> {
        let name = fake.unique().slug();
        create!(Library {
            slug: format!("/acme/{name}"),
            title: name.clone(),
            description: fake.sentence(),
            repo_url: format!("https://github.com/acme/{name}"),
        })
    }
}
