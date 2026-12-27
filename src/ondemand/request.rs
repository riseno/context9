//! A lookup of a library nobody added. The gates run cheapest first: the name's shape, a library
//! already on its way, what earlier lookups remembered, the pending cap, the caller's and
//! everyone's quota, then the registries, the operator's policy and the GitHub API, and only then
//! a write: the library row and one queued index run, the cap checked again under one lock. A
//! failed first run started again passes the same cap and quota.

use std::time::Duration;

use context9_core::LibraryId;
use laravel::model::update;
use laravel::rate_limit::{self, Limit, TooManyAttempts};
use laravel::time::ToSpan;
use laravel::{cache, db};
use serde::{Deserialize, Serialize};

use crate::config::limits::Limits;
use crate::config::ondemand::OnDemand;
use crate::http::guards::{KeyId, current_key};
use crate::http::middleware::client_network::hashed_client_network;
use crate::ingest::host::{self, Host, RepoMeta};
use crate::ingest::license;
use crate::ingest::register::{self, RegisterError};
use crate::models::{FoundVia, Library, LibraryKind, LibraryOrigin, LibraryVersion, Takedown, VersionState, takedown};
use crate::ondemand::source::{self, Resolved, Source};
use crate::ondemand::status::{self, Status};
use crate::ondemand::{name, policy};
use crate::workflows::IndexLibraryVersion;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// Off, a name that is no package name, or an ID that must not start anything.
    Disabled,
    /// A served library to answer from instead.
    Ready(String),
    Pending {
        slug: String,
        eta_seconds: u64,
    },
    Failed {
        slug: String,
        reason: String,
        retry_in_seconds: u64,
    },
    Rejected {
        slug: String,
        reason: String,
    },
    /// Nothing found; remembered for `ONDEMAND_MISS_TTL_MINUTES`.
    Unknown,
    Throttled {
        retry_after_seconds: u64,
    },
    /// Not now, and nothing remembered: `ONDEMAND_MAX_PENDING` runs are already queued or indexing,
    /// or a registry or the GitHub API did not answer.
    Busy,
}

/// What a lookup of a name or ID found, so the next one asks nobody.
#[derive(Serialize, Deserialize)]
#[serde(tag = "found", rename_all = "snake_case")]
enum Remembered {
    Unknown,
    Rejected {
        slug: String,
        reason: String,
    },
    /// The name stands for this library.
    Known {
        slug: String,
    },
}

/// A library the agent named, as `libraryName`, that no served library matches exactly.
pub async fn request_by_name(name: &str) -> laravel::Result<Lookup> {
    let Some(name) = name::plausible(name) else {
        return Ok(Lookup::Disabled);
    };
    if let Some(slug) = unserved_named(name).await?
        && let Some(lookup) = known(&slug).await?
    {
        return Ok(lookup);
    }
    let config = OnDemand::current();
    if !config.enabled {
        return Ok(Lookup::Disabled);
    }
    let key = format!("ondemand:name:{}:{}", policy::fingerprint(&config), name.to_lowercase());
    if let Some(lookup) = remembered(&key).await? {
        return Ok(lookup);
    }
    if let Some(stopped) = admit(&config).await? {
        return Ok(stopped);
    }
    let lookup = match source::resolve(name).await? {
        Resolved::Found(Source::Git { clone_url, found_via }) => {
            add(LibraryKind::Git, &clone_url, 0, found_via, &config).await?
        }
        Resolved::Found(Source::Llmstxt { url }) => {
            add(LibraryKind::Llmstxt, &url, 0, FoundVia::Registry, &config).await?
        }
        Resolved::Unknown => Lookup::Unknown,
        Resolved::Unanswered => Lookup::Busy,
    };
    remember(&key, &lookup, true, &config).await?;
    Ok(lookup)
}

/// A library ID the agent asked for that is not served: `/owner/name` is looked for on GitHub.
/// IDs of the other kinds and hosts, and of operator libraries, start nothing; a library taken
/// down answers so, whoever added it.
pub async fn request_by_id(id: &LibraryId) -> laravel::Result<Lookup> {
    let slug = id.slug();
    if let Some(library) = Library::first_where(Library::slug.eq(&slug)).await? {
        if Takedown::covers(&library.slug, &library.repo_url).await? {
            return Ok(rejected(&slug, takedown::REASON));
        }
        return Ok(match library.origin {
            LibraryOrigin::OnDemand => known(&slug).await?.unwrap_or(Lookup::Unknown),
            LibraryOrigin::Operator => Lookup::Disabled,
        });
    }
    let config = OnDemand::current();
    let Some((owner, name)) = name::github_repo(id).filter(|_| config.enabled) else {
        return Ok(Lookup::Disabled);
    };
    let key = format!("ondemand:id:{}:{slug}", policy::fingerprint(&config));
    if let Some(lookup) = remembered(&key).await? {
        return Ok(lookup);
    }
    if let Some(stopped) = admit(&config).await? {
        return Ok(stopped);
    }
    let url = format!("https://github.com/{owner}/{name}");
    let min_stars = policy::min_stars(&url, &config);
    let lookup = add(LibraryKind::Git, &url, min_stars, FoundVia::Id, &config).await?;
    remember(&key, &lookup, false, &config).await?;
    Ok(lookup)
}

/// The library an earlier lookup of this name registered and that is on its way: not served, and
/// neither withdrawn nor moved, which would keep the name from being looked up again.
// ponytail: reads every unserved on-demand library and matches in Rust; ceiling: thousands of
// them (rejected ones stay), add a normalized-name column if this read grows slow.
async fn unserved_named(name: &str) -> laravel::Result<Option<String>> {
    let rows = db::query!(
        "SELECT l.slug, l.title FROM libraries l
         JOIN library_versions v ON v.library_id = l.id AND v.is_default
         WHERE l.origin = 'on_demand' AND l.state NOT IN ('disallowed', 'redirect') AND v.generation = 0
         ORDER BY l.id"
    )
    .select()
    .await?;
    for row in &rows {
        let (slug, title): (String, String) = (row.try_get("slug")?, row.try_get("title")?);
        if name::is_match(name, &title, &slug) {
            return Ok(Some(slug));
        }
    }
    Ok(None)
}

async fn remembered(key: &str) -> laravel::Result<Option<Lookup>> {
    Ok(match cache::get::<Remembered>(key).await? {
        None => None,
        Some(Remembered::Unknown) => Some(Lookup::Unknown),
        Some(Remembered::Rejected { slug, reason }) => Some(Lookup::Rejected { slug, reason }),
        // A library removed since is looked up again.
        Some(Remembered::Known { slug }) => known(&slug).await?,
    })
}

/// Remembers what a lookup of a name (`by_name`) or an ID found, so the next one asks nobody:
/// nothing found for `ONDEMAND_MISS_TTL_MINUTES`; the library a name stands for, or its refusal,
/// for `ONDEMAND_NAME_TTL_HOURS`, after which the name is looked up again in case the answer was
/// wrong; an ID's refusal for `ONDEMAND_REJECT_TTL_HOURS`. The key holds the
/// [`policy::fingerprint`], so a change to the settings that refuse ends all of it.
async fn remember(key: &str, lookup: &Lookup, by_name: bool, config: &OnDemand) -> laravel::Result<()> {
    let name_minutes = config.name_ttl_hours.saturating_mul(60);
    let (found, minutes) = match lookup {
        Lookup::Unknown => (Remembered::Unknown, config.miss_ttl_minutes),
        Lookup::Rejected { slug, reason } => (
            Remembered::Rejected {
                slug: slug.clone(),
                reason: reason.clone(),
            },
            match by_name {
                true => name_minutes,
                false => config.reject_ttl_hours.saturating_mul(60),
            },
        ),
        Lookup::Ready(slug) | Lookup::Pending { slug, .. } | Lookup::Failed { slug, .. } => (
            Remembered::Known { slug: slug.clone() },
            match by_name {
                true => name_minutes,
                false => config.miss_ttl_minutes,
            },
        ),
        Lookup::Disabled | Lookup::Throttled { .. } | Lookup::Busy => return Ok(()),
    };
    cache::put(key, found, Duration::from_secs(minutes.saturating_mul(60))).await
}

/// What stops a lookup that would queue a run: the pending cap, checked first so a full queue
/// costs no quota, then one attempt against the caller's quota and everyone's.
pub(crate) async fn admit(config: &OnDemand) -> laravel::Result<Option<Lookup>> {
    if pending_cap_reached(config).await? {
        return Ok(Some(Lookup::Busy));
    }
    spend_quota(config).await
}

/// One attempt against the caller's hourly quota, its key's or else its network's, then against
/// everyone's hourly and daily ones, which no number of keys lifts.
async fn spend_quota(config: &OnDemand) -> laravel::Result<Option<Lookup>> {
    let limits = Limits::current();
    let per_hour = |max: u64| Limit::per_hour(u32::try_from(max).unwrap_or(u32::MAX).max(1));
    let caller = match current_key() {
        Some(KeyId(id)) => (
            format!("ondemand:key:{id}"),
            per_hour(limits.ondemand_key_per_hour.into()),
        ),
        None => (
            format!("ondemand:ip:{}", hashed_client_network()),
            per_hour(config.per_ip_per_hour),
        ),
    };
    let quotas = [
        caller,
        ("ondemand:global".to_owned(), per_hour(config.global_per_hour)),
        (
            "ondemand:global:day".to_owned(),
            Limit::per_day(limits.ondemand_daily_global.max(1)),
        ),
    ];
    let throttled = |limited: TooManyAttempts| Lookup::Throttled {
        retry_after_seconds: limited.retry_after().as_secs().max(1),
    };
    // All are checked before any is spent, so a lookup one refuses spends none of the others.
    for (key, limit) in &quotas {
        if let Err(limited) = rate_limit::check(key, *limit).await? {
            return Ok(Some(throttled(limited)));
        }
    }
    for (key, limit) in &quotas {
        if let Err(limited) = rate_limit::attempt(key, *limit).await? {
            return Ok(Some(throttled(limited)));
        }
    }
    Ok(None)
}

/// Whether `ONDEMAND_MAX_PENDING` first runs are queued or indexing. A withdrawn or moved library's
/// versions wait for no run, so they leave the count.
async fn pending_cap_reached(config: &OnDemand) -> laravel::Result<bool> {
    let rows = db::query!(
        "SELECT count(*) AS pending FROM library_versions v JOIN libraries l ON l.id = v.library_id
         WHERE l.origin = 'on_demand' AND l.state NOT IN ('disallowed', 'redirect')
           AND v.is_default AND v.generation = 0 AND v.state IN ('queued', 'indexing')"
    )
    .select()
    .await?;
    let pending: i64 = rows.first().map(|row| row.try_get("pending")).transpose()?.unwrap_or(0);
    Ok(u64::try_from(pending).unwrap_or(0) >= config.max_pending)
}

/// Whether a lookup may add no library: `LIBRARY_CAP` are held, or `ONDEMAND_LIBRARY_CAP` of the
/// lookups' own. A cap of 0 is none.
async fn no_room_for_a_lookup() -> laravel::Result<bool> {
    let limits = Limits::current();
    let full = |cap: u64, held: u64| cap > 0 && held >= cap;
    Ok(full(limits.library_cap, Library::counted().await?)
        || full(limits.ondemand_library_cap, Library::counted_on_demand().await?))
}

/// Whether `LIBRARY_CAP` refuses an approval: the lookups' libraries, capped on their own, are not
/// counted, so they never fill it against an operator. A cap of 0 is none.
pub(crate) async fn no_room_for_an_approval() -> laravel::Result<bool> {
    let cap = Limits::current().library_cap;
    // Two reads, so a library withdrawn between them must not wrap the difference.
    Ok(cap > 0
        && Library::counted()
            .await?
            .saturating_sub(Library::counted_on_demand().await?)
            >= cap)
}

/// The lookup for a library that has a row: its status, or a new run once a failed one is due
/// again. `None` when there is no such library.
async fn known(slug: &str) -> laravel::Result<Option<Lookup>> {
    match status::status_of(slug).await? {
        Some(Status::RetryDue) => retry(slug).await.map(Some),
        status => Ok(status.map(|status| lookup_of(slug, status))),
    }
}

/// A failed first run that is due again queues a run like a new library does: it needs room and
/// quota, then restarts under the library's lock.
async fn retry(slug: &str) -> laravel::Result<Lookup> {
    let config = OnDemand::current();
    if !config.enabled {
        return Ok(Lookup::Disabled);
    }
    if let Some(stopped) = admit(&config).await? {
        return Ok(stopped);
    }
    let lookup = locked(&format!("ondemand:add:{slug}"), || existing(slug, &config)).await?;
    Ok(lookup.unwrap_or(Lookup::Unknown))
}

/// [`known`] for a caller holding the library's lock that was admitted.
async fn existing(slug: &str, config: &OnDemand) -> laravel::Result<Option<Lookup>> {
    match status::status_of(slug).await? {
        Some(Status::RetryDue) => restart(slug, config).await.map(Some),
        status => Ok(status.map(|status| lookup_of(slug, status))),
    }
}

fn lookup_of(slug: &str, status: Status) -> Lookup {
    let slug = slug.to_owned();
    match status {
        Status::Ready => Lookup::Ready(slug),
        Status::Pending { eta_seconds } => Lookup::Pending { slug, eta_seconds },
        Status::Failed {
            reason,
            retry_in_seconds,
        } => Lookup::Failed {
            slug,
            reason,
            retry_in_seconds,
        },
        Status::Rejected { reason } => Lookup::Rejected { slug, reason },
        Status::RetryDue => unreachable!("a due retry is restarted, not reported"),
    }
}

/// Runs `work` holding the lock `key`: a library's (`ondemand:add:{slug}`), so two lookups of one
/// library never both register it or both restart it and the second finds what the first did, or
/// the queue's.
async fn locked<F, Fut, T>(key: &str, work: F) -> laravel::Result<T>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = laravel::Result<T>>,
{
    cache::lock(key, 2.minutes())?.block(30.seconds()).get(work).await
}

/// Runs `work`, which queues a first run, when the pending cap has room, holding the lock every
/// such run is queued under, so concurrent lookups never pass the cap together.
async fn with_room<F, Fut>(config: &OnDemand, work: F) -> laravel::Result<Lookup>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = laravel::Result<Lookup>>,
{
    locked("ondemand:queue", || async {
        match pending_cap_reached(config).await? {
            true => Ok(Lookup::Busy),
            false => work().await,
        }
    })
    .await
}

/// Why the operator's policy refuses a library.
pub(crate) const NOT_ALLOWED: &str = "it is not allowed on this server";

/// The found source as a library: refused when taken down, an existing one's status, else the
/// operator's policy and the GitHub API's view (with at least `min_stars`), then the library row
/// and its first run.
pub(crate) async fn add(
    kind: LibraryKind,
    target: &str,
    min_stars: i64,
    found_via: FoundVia,
    config: &OnDemand,
) -> laravel::Result<Lookup> {
    let Ok(slug) = register::slug_for(kind, target) else {
        return Ok(Lookup::Unknown);
    };
    locked(&format!("ondemand:add:{slug}"), || async {
        if Takedown::covers(&slug, target).await? {
            return Ok(rejected(&slug, takedown::REASON));
        }
        if let Some(lookup) = existing(&slug, config).await? {
            return Ok(lookup);
        }
        // Registry answers were host-checked in `source`; an ID or a GitHub search hit was not.
        if !policy::slug_allowed(&slug, config) || (kind == LibraryKind::Git && !policy::host_allowed(target, config)) {
            return Ok(rejected(&slug, NOT_ALLOWED));
        }
        if kind == LibraryKind::Git
            && let Some(lookup) = precheck(target, &slug, min_stars).await
        {
            return Ok(lookup);
        }
        start(kind, target, found_via, config).await
    })
    .await
}

/// The GitHub `size` from which a repository is refused before its clone. `size` is the whole
/// history, which a depth-1 clone does not fetch, so only one at GitHub's own recommended ceiling
/// is; under it, the clone's own cap (`INGEST_MAX_CLONE_BYTES`) decides.
const MAX_REPO_KB: i64 = 5 * 1024 * 1024;

/// What GitHub already says about the repository, so a clone that would be refused is never
/// made: a private (a scoped token shows them) or archived repository, a history of 5 GB or more,
/// fewer than `min_stars`, or a licence GitHub names that the pipeline would refuse. No licence (or
/// GitHub's `NOASSERTION`) leaves the licence to the cloned file. A failed API call (60 an hour
/// without `GITHUB_TOKEN`) checks none of it, so the lookup is tried again later, a trusted
/// owner's too.
pub(crate) async fn precheck(clone_url: &str, slug: &str, min_stars: i64) -> Option<Lookup> {
    checked(clone_url, slug, min_stars).await.err()
}

/// [`precheck`], with what GitHub said of a repository it lets through; `None` off GitHub.
pub(crate) async fn checked(clone_url: &str, slug: &str, min_stars: i64) -> Result<Option<RepoMeta>, Lookup> {
    if Host::from_url(clone_url) != Host::GitHub {
        return Ok(None);
    }
    let meta = match host::find(clone_url).await {
        Ok(Some(meta)) => meta,
        Ok(None) => return Err(Lookup::Unknown),
        Err(_) => return Err(Lookup::Busy),
    };
    let reason = match meta.license.as_deref() {
        _ if meta.private => "the repository is not public".to_owned(),
        _ if meta.archived => "the repository is archived".to_owned(),
        _ if meta.size_kb.is_some_and(|size| size >= MAX_REPO_KB) => "the repository is 5 GB or more".to_owned(),
        _ if meta.stars.unwrap_or(0) < min_stars => format!("the repository has fewer than {min_stars} stars"),
        Some(id) if license::known(id).is_none() => license::not_indexed(Some(id)),
        _ => return Ok(Some(meta)),
    };
    Err(rejected(slug, &reason))
}

fn rejected(slug: &str, reason: &str) -> Lookup {
    Lookup::Rejected {
        slug: slug.to_owned(),
        reason: reason.to_owned(),
    }
}

async fn start(kind: LibraryKind, target: &str, found_via: FoundVia, config: &OnDemand) -> laravel::Result<Lookup> {
    with_room(config, || async {
        if no_room_for_a_lookup().await? {
            return Ok(Lookup::Busy);
        }
        let registered = match register::register_on_demand(kind, target, found_via).await {
            Ok(registered) => registered,
            Err(RegisterError::Other(error)) => return Err(error),
            // Taken by another repository's URL, or not a repository after all.
            Err(RegisterError::Exists(_) | RegisterError::Invalid(_)) => return Ok(Lookup::Unknown),
        };
        IndexLibraryVersion::new(registered.version.id)
            .start_once(LibraryOrigin::OnDemand)
            .await?;
        Ok(Lookup::Pending {
            slug: registered.library.slug,
            eta_seconds: config.eta_seconds,
        })
    })
    .await
}

/// Starts the failed first run again: the version is queued anew, so it reads as pending.
async fn restart(slug: &str, config: &OnDemand) -> laravel::Result<Lookup> {
    with_room(config, || async {
        // A failed first run holds no place, so starting it again takes one.
        if no_room_for_a_lookup().await? {
            return Ok(Lookup::Busy);
        }
        let library = Library::query().filter(Library::slug.eq(slug)).first_or_fail().await?;
        let mut version = LibraryVersion::query()
            .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(true))
            .first_or_fail()
            .await?;
        update!(version {
            state: VersionState::Queued,
            error: None::<String>,
        })
        .await?;
        IndexLibraryVersion::new(version.id)
            .start_once(LibraryOrigin::OnDemand)
            .await?;
        Ok(Lookup::Pending {
            slug: slug.to_owned(),
            eta_seconds: config.eta_seconds,
        })
    })
    .await
}
