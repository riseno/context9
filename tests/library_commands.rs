mod support;

use app::config::ingest::Ingest;
use app::ingest::license;
use app::ingest::register::{self, RegisterError};
use app::models::{
    Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Takedown, VersionState, takedown,
};
use app::workflows::IndexLibraryVersion;
use laravel::db;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::workflow::{self, RunId, Started};
use support::fake_embeddings;
use support::git::Repo;

#[test]
fn slugs_for_every_kind() {
    let slug = |kind, target| register::slug_for(kind, target).expect(target);

    assert_eq!(slug(LibraryKind::Git, "Acme/Demo"), "/acme/demo");
    assert_eq!(slug(LibraryKind::Git, "https://github.com/Acme/Demo.git"), "/acme/demo");
    assert_eq!(
        slug(LibraryKind::Git, "https://www.GitHub.com/acme/demo/"),
        "/acme/demo"
    );
    assert_eq!(
        slug(LibraryKind::Git, "https://gitlab.com/Acme/Demo"),
        "/gitlab.com/acme~demo"
    );
    assert_eq!(
        slug(LibraryKind::Git, "https://Git.Example.com:8443/org/lib.git"),
        "/git.example.com:8443/org~lib"
    );
    assert_eq!(
        slug(LibraryKind::Llmstxt, "https://Docs.Example.com/llms.txt"),
        "/llmstxt/docs.example.com"
    );
    assert_eq!(
        slug(LibraryKind::Website, "https://docs.example.com/guide/"),
        "/websites/docs.example.com-guide"
    );
    assert_eq!(
        slug(LibraryKind::Openapi, "https://api.example.com/v1/openapi.json"),
        "/openapi/api.example.com-v1-openapi.json"
    );
    assert_eq!(
        slug(LibraryKind::Website, &format!("https://a.test/{}", "x".repeat(300))).len(),
        110
    );

    for (kind, target) in [
        (LibraryKind::Llmstxt, "http://docs.example.com/llms.txt"),
        (LibraryKind::Website, "docs.example.com"),
        (LibraryKind::Openapi, "https://"),
        (LibraryKind::Git, "nonsense"),
        (LibraryKind::Git, "https://github.com\\@127.0.0.1/acme/demo"),
        (LibraryKind::Git, "https://user:pw@github.com/acme/demo"),
        (LibraryKind::Git, "https://github.com/acme/demo#readme"),
        (
            LibraryKind::Git,
            &format!("https://github.com/acme/{}", "x".repeat(300)),
        ),
    ] {
        assert!(
            matches!(register::slug_for(kind, target), Err(RegisterError::Invalid(_))),
            "{target}"
        );
    }
}

#[test]
fn normalize_slug_accepts_case_and_a_missing_slash() {
    for input in ["Acme/Demo", "/Acme/Demo", "/acme/demo"] {
        assert_eq!(register::normalize_slug(input).expect(input), "/acme/demo");
    }
    assert_eq!(
        register::normalize_slug("/GitLab.com/Acme~Demo").expect("host slug"),
        "/gitlab.com/acme~demo"
    );
    for input in ["nonsense", "/acme/demo/v1", ""] {
        assert!(
            matches!(register::normalize_slug(input), Err(RegisterError::Invalid(_))),
            "{input}"
        );
    }
}

#[test]
fn a_sync_index_with_a_run_in_progress_is_an_error() {
    let id: RunId = "0198c3a0-7d6e-7c41-9a55-2f1f6f2f7a10".parse().unwrap();

    let error = register::ensure_started(Started::Existing(id), true).expect_err("existing");
    assert!(error.to_string().contains("already in progress"), "{error}");
    assert!(register::ensure_started(Started::Existing(id), false).is_ok());
    assert!(register::ensure_started(Started::New(id), true).is_ok());
}

#[laravel::test]
async fn register_creates_the_library_and_its_default_version(_app: Application) -> laravel::Result<()> {
    let target = "https://docs.example.com/guide/";
    let registered = register::register(LibraryKind::Website, target, None, None)
        .await
        .expect("registered");

    assert_eq!(registered.library.slug, "/websites/docs.example.com-guide");
    assert_eq!(registered.library.kind, LibraryKind::Website);
    assert_eq!(registered.library.repo_url, target);
    assert_eq!(registered.version.label, "latest");
    assert!(registered.version.is_default);
    assert!(matches!(
        register::register(LibraryKind::Website, target, None, None).await,
        Err(RegisterError::Exists(slug)) if slug == "/websites/docs.example.com-guide"
    ));
    assert!(matches!(
        register::register(
            LibraryKind::Llmstxt,
            "https://docs.example.com/llms.txt",
            Some("main"),
            None
        )
        .await,
        Err(RegisterError::Invalid(_))
    ));
    Ok(())
}

#[laravel::test]
async fn reindex_and_remove_accept_any_form_of_the_slug(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[(
        "docs/a.md",
        "# A\n\nThe demo library routes requests to handlers in your app.\n",
    )]);

    app.command(&format!("library:add Acme/Demo --url {} --sync", repo.url()))
        .await
        .assert_successful();
    app.command("library:reindex acme/demo --sync")
        .await
        .assert_successful();
    assert_eq!(
        LibraryVersion::query().first_or_fail().await?.state,
        VersionState::Finalized
    );
    app.command("library:remove /Acme/Demo").await.assert_successful();
    app.assert_database_empty("libraries").await;
    Ok(())
}

#[laravel::test]
async fn add_takes_a_kind_and_rejects_git_options_for_other_kinds(app: Application) {
    let _http = laravel::http::client::fake();
    app.command("library:add --kind website https://docs.example.com/guide/")
        .await
        .assert_successful()
        .assert_error_output_contains("Added /websites/docs.example.com-guide.");
    let library = Library::query().first_or_fail().await.unwrap();
    assert_eq!(library.kind, LibraryKind::Website);
    app.command("library:add --kind llmstxt https://docs.example.com/llms.txt --ref main")
        .await
        .assert_failed();
    app.command("library:add --kind nonsense https://docs.example.com/")
        .await
        .assert_failed();
}

#[path = "../database/migrations/2026_12_25_100000_reslug_git_libraries_off_github.rs"]
mod reslug;

#[laravel::test]
async fn git_libraries_off_github_are_reslugged(_app: Application) -> laravel::Result<()> {
    let library = async |slug: &str, repo_url: &str| {
        create!(Library::factory() {
            slug,
            kind: LibraryKind::Git,
            repo_url,
        })
        .await
    };
    let gitlab = library("/acme/demo", "https://www.gitlab.com/Acme/Demo").await?;
    let github = library("/acme/tool", "https://github.com/acme/tool").await?;
    let mirror = library("/acme/mirror", "https://git.example.com/other/thing").await?;
    let moved = create!(Library::factory() {
        slug: "/acme/old",
        kind: LibraryKind::Git,
        repo_url: "https://github.com/acme/old",
        redirect_to: "/acme/demo",
    })
    .await?;

    laravel::db::transaction(async |tx| reslug::migrate(tx).await).await?;

    let slug = async |library: &Library| Library::find_or_fail(library.id).await.map(|library| library.slug);
    assert_eq!(slug(&gitlab).await?, "/gitlab.com/acme~demo");
    assert_eq!(slug(&github).await?, "/acme/tool");
    assert_eq!(
        slug(&mirror).await?,
        "/acme/mirror",
        "a clone URL of its own keeps its slug"
    );
    let moved = Library::find_or_fail(moved.id).await?;
    assert_eq!(moved.redirect_to.as_deref(), Some("/gitlab.com/acme~demo"));
    Ok(())
}

#[test]
fn reserved_github_owners_get_host_qualified_ids() {
    let slug = |target| register::slug_for(LibraryKind::Git, target).expect(target);

    assert_eq!(slug("Websites/Docs"), "/github.com/websites~docs");
    assert_eq!(slug("LlmsTxt/x"), "/github.com/llmstxt~x");
    assert_eq!(slug("openapi/y"), "/github.com/openapi~y");
    assert_eq!(slug("acme/websites"), "/acme/websites");
    assert_eq!(slug("https://github.com/websites/docs"), "/github.com/websites~docs");
    assert_eq!(
        slug("https://www.github.com/websites/docs"),
        "/github.com/websites~docs"
    );
    assert_eq!(slug("https://gitlab.com/websites/docs"), "/gitlab.com/websites~docs");
}

#[laravel::test]
async fn a_website_and_a_github_owner_named_websites_coexist(_app: Application) -> laravel::Result<()> {
    let website = register::register(LibraryKind::Website, "https://docs.example.com/", None, None)
        .await
        .expect("website");
    let git = register::register(LibraryKind::Git, "websites/docs.example.com", None, None)
        .await
        .expect("git");

    assert_eq!(website.library.slug, "/websites/docs.example.com");
    assert_eq!(git.library.slug, "/github.com/websites~docs.example.com");
    Ok(())
}

#[path = "../database/migrations/2026_12_26_100000_reslug_reserved_github_owners.rs"]
mod reslug_reserved;

#[laravel::test]
async fn reserved_github_owners_are_reslugged(_app: Application) -> laravel::Result<()> {
    let library = async |slug: &str, kind: LibraryKind, repo_url: &str| {
        create!(Library::factory() { slug, kind, repo_url }).await
    };
    let github = library("/websites/docs", LibraryKind::Git, "https://github.com/Websites/Docs").await?;
    let www = library("/openapi/spec", LibraryKind::Git, "https://www.github.com/openapi/spec").await?;
    let mirror = library(
        "/llmstxt/mirror",
        LibraryKind::Git,
        "https://git.example.com/other/thing",
    )
    .await?;
    let site = library("/websites/x", LibraryKind::Website, "https://github.com/websites/x").await?;
    let plain = library("/acme/websites", LibraryKind::Git, "https://github.com/acme/websites").await?;
    let moved = create!(Library::factory() {
        slug: "/acme/old",
        kind: LibraryKind::Git,
        repo_url: "https://github.com/acme/old",
        redirect_to: "/websites/docs",
    })
    .await?;

    laravel::db::transaction(async |tx| reslug_reserved::migrate(tx).await).await?;

    let slug = async |library: &Library| Library::find_or_fail(library.id).await.map(|library| library.slug);
    assert_eq!(slug(&github).await?, "/github.com/websites~docs");
    assert_eq!(slug(&www).await?, "/github.com/openapi~spec");
    assert_eq!(
        slug(&mirror).await?,
        "/llmstxt/mirror",
        "a clone URL of its own keeps its slug"
    );
    assert_eq!(slug(&site).await?, "/websites/x", "a website keeps its slug");
    assert_eq!(slug(&plain).await?, "/acme/websites");
    let moved = Library::find_or_fail(moved.id).await?;
    assert_eq!(moved.redirect_to.as_deref(), Some("/github.com/websites~docs"));
    Ok(())
}

/// An on-demand library under `license`, with its default version.
async fn on_demand(license: Option<&str>, state: LibraryState) -> laravel::Result<(Library, LibraryVersion)> {
    let library = create!(Library::factory() {
        slug: "/django/django",
        repo_url: "https://github.com/django/django",
        origin: LibraryOrigin::OnDemand,
        license: license.map(str::to_owned),
        state,
    })
    .await?;
    let version = create!(LibraryVersion {
        library_id: library.id,
        label: "latest",
        is_default: true,
        error: "licence sspl-1.0 is not an OSI-approved licence we index.",
    })
    .await?;
    Ok((library, version))
}

/// `library:adopt` fails with `message`, leaving the library on demand and nothing started.
async fn adopt_refused(app: &Application, library: &Library, message: &str) -> laravel::Result<()> {
    let workflows = workflow::fake();
    app.command("library:adopt /django/django")
        .await
        .assert_failed()
        .assert_error_output_contains(message);
    assert_eq!(Library::find_or_fail(library.id).await?.origin, LibraryOrigin::OnDemand);
    workflows.assert_nothing_started();
    Ok(())
}

#[laravel::test]
async fn adopt_makes_an_on_demand_library_the_operators(app: Application) -> laravel::Result<()> {
    let (library, version) = on_demand(Some("bsd-3-clause"), LibraryState::Active).await?;
    let workflows = workflow::fake();

    app.command("library:adopt Django/Django").await.assert_successful();

    let library = Library::find_or_fail(library.id).await?;
    assert_eq!(library.origin, LibraryOrigin::Operator);
    assert_eq!(Ingest::for_library(&library).max_files, Ingest::current().max_files);
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == version.id && run.force);
    Ok(())
}

#[laravel::test]
async fn adopt_refuses_an_operator_library(app: Application) -> laravel::Result<()> {
    let (mut library, _) = on_demand(Some("mit"), LibraryState::Active).await?;
    update!(library {
        origin: LibraryOrigin::Operator
    })
    .await?;
    let workflows = workflow::fake();

    app.command("library:adopt /django/django")
        .await
        .assert_failed()
        .assert_error_output_contains("/django/django is already the operator's");
    workflows.assert_nothing_started();
    Ok(())
}

#[laravel::test]
async fn adopt_refuses_a_disallowed_or_taken_down_library(app: Application) -> laravel::Result<()> {
    let (mut library, _) = on_demand(Some("mit"), LibraryState::Disallowed).await?;
    adopt_refused(
        &app,
        &library,
        "licence sspl-1.0 is not an OSI-approved licence we index",
    )
    .await?;

    update!(library {
        state: LibraryState::Active
    })
    .await?;
    create!(Takedown {
        slug: "/django/old-name",
        repo_url: "https://github.com/django/django",
        reason: "asked",
        requested_by: "an issue",
    })
    .await?;
    adopt_refused(&app, &library, takedown::REASON).await
}

#[laravel::test]
async fn adopt_checks_the_licence_first(app: Application) -> laravel::Result<()> {
    let (mut library, _) = on_demand(Some("sspl-1.0"), LibraryState::Active).await?;
    adopt_refused(&app, &library, &license::not_indexed(Some("sspl-1.0"))).await?;

    update!(library {
        license: None::<String>
    })
    .await?;
    adopt_refused(&app, &library, &license::not_indexed(None)).await
}

#[laravel::test]
async fn add_takes_a_docs_url(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake();
    app.command("library:add --kind website https://docs.example.com/ --docs-url http://serde.rs/")
        .await
        .assert_failed();
    app.assert_database_empty("libraries").await;
    app.command("library:add --kind website https://docs.example.com/ --docs-url https://bot:hunter2@serde.rs/")
        .await
        .assert_failed()
        .assert_error_output_contains("--docs-url")
        .assert_error_output_missing("hunter2")
        .assert_output_missing("hunter2");

    app.command("library:add --kind website https://docs.example.com/ --docs-url https://serde.rs")
        .await
        .assert_successful();
    let library = Library::query().first_or_fail().await?;
    assert_eq!(library.docs_url.as_deref(), Some("https://serde.rs/"));
    Ok(())
}

#[laravel::test]
async fn the_docs_site_switch_needs_an_operator_library_a_docs_url_and_a_licence_note(
    app: Application,
) -> laravel::Result<()> {
    let mut library = create!(Library::factory() { slug: "/acme/demo" }).await?;
    let refused = async |args: &str, about: &str| {
        app.command(&format!("library:docs-site /acme/demo {args}"))
            .await
            .assert_failed()
            .assert_error_output_contains(about);
    };

    refused("--enable --licence checked", "library:add --docs-url").await;
    refused("--enable --licence checked", "feedback and query statistics").await;
    update!(library {
        docs_url: Some("https://docs.example.com/".to_owned())
    })
    .await?;
    refused("--enable", "--licence").await;
    refused("--enable --licence '  '", "--licence").await;
    refused(&format!("--enable --licence {}", "x".repeat(301)), "300").await;
    refused("", "--enable or --disable").await;
    refused("--enable --disable --licence checked", "--enable or --disable").await;
    refused("--disable --licence checked", "--licence").await;
    update!(library {
        origin: LibraryOrigin::OnDemand
    })
    .await?;
    refused("--enable --licence checked", "on-demand").await;
    let mut library = Library::find_or_fail(library.id).await?;
    update!(library {
        origin: LibraryOrigin::Operator,
        kind: LibraryKind::Website
    })
    .await?;
    refused("--enable --licence checked", "not a git repository").await;
    let library = Library::find_or_fail(library.id).await?;
    assert!(!library.docs_site_enabled && library.docs_site_licence.is_none());
    Ok(())
}

#[laravel::test]
async fn list_shows_the_docs_site_licence_note(app: Application) -> laravel::Result<()> {
    create!(Library::factory() { slug: "/acme/plain" }).await?;
    create!(Library::factory() {
        slug: "/acme/sited",
        docs_url: "https://docs.example.com/",
    })
    .await?;
    app.command("library:docs-site /acme/sited --enable --licence 'MIT, site footer'")
        .await
        .assert_successful();

    app.command("library:list")
        .await
        .assert_successful()
        .assert_output_contains("/acme/plain")
        .assert_output_contains("MIT, site footer");
    Ok(())
}

#[path = "../database/migrations/2027_01_02_100000_docs_site_switch.rs"]
mod docs_site_switch;

#[laravel::test]
async fn the_docs_site_switch_is_off_for_existing_libraries(_app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() {}).await?;
    db::query!("ALTER TABLE libraries DROP COLUMN docs_site_enabled, DROP COLUMN docs_site_licence")
        .statement()
        .await?;

    laravel::db::transaction(async |tx| docs_site_switch::migrate(tx).await).await?;

    let library = Library::find_or_fail(library.id).await?;
    assert!(!library.docs_site_enabled && library.docs_site_licence.is_none());
    Ok(())
}
