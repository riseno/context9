mod support;

use std::path::PathBuf;

use app::ingest::host::{self, Host, RepoMeta};
use app::ingest::register::{self, RegisterError};
use app::ingest::{git, license, pipeline};
use app::models::{Library, LibraryKind};
use laravel::http::client::{self, FakeResponse};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::json;
use support::git::Repo;
use support::{MIT, noise};

fn json_body(value: serde_json::Value) -> FakeResponse {
    client::response()
        .header("content-type", "application/json")
        .body(value.to_string())
}

fn remote_only() -> Application {
    app::testing::configure()
        .with_env("INGEST_ALLOW_LOCAL", "false")
        .create()
}

#[test]
fn hosts_come_from_the_url() {
    for (url, expected) in [
        ("https://github.com/acme/demo", Host::GitHub),
        ("https://www.github.com/acme/demo", Host::GitHub),
        ("https://gitlab.com/acme/demo", Host::GitLab),
        ("https://bitbucket.org/acme/demo", Host::Bitbucket),
        ("https://www.bitbucket.org/acme/demo", Host::Bitbucket),
        ("https://gitlab.example.com/acme/demo", Host::Other),
        ("https://github.com.evil.example/acme/demo", Host::Other),
        ("file:///tmp/repo.git", Host::Other),
    ] {
        assert_eq!(Host::from_url(url), expected, "{url}");
    }
}

#[test]
fn blob_urls_per_host() {
    let link = |base: &str, anchor| Host::from_url(base).blob_url(base, "abc", "docs/a b.md", anchor);
    assert_eq!(
        link("https://github.com/acme/demo", Some("intro")),
        "https://github.com/acme/demo/blob/abc/docs/a%20b.md#intro"
    );
    assert_eq!(
        link("https://gitlab.com/acme/demo", Some("intro")),
        "https://gitlab.com/acme/demo/-/blob/abc/docs/a%20b.md#intro"
    );
    assert_eq!(
        link("https://bitbucket.org/acme/demo", Some("intro")),
        "https://bitbucket.org/acme/demo/src/abc/docs/a%20b.md"
    );
    assert_eq!(
        link("https://git.example.com/acme/demo", Some("intro")),
        "https://git.example.com/acme/demo/blob/abc/docs/a%20b.md#intro"
    );
    assert_eq!(
        link("https://github.com/acme/demo", None),
        "https://github.com/acme/demo/blob/abc/docs/a%20b.md"
    );
}

#[laravel::test(app = remote_only)]
async fn metadata_github(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "api.github.com/repos/acme/demo",
        json_body(json!({
            "description": "A demo library.",
            "stargazers_count": 1200,
            "default_branch": "trunk",
            "created_at": "2015-01-02T03:04:05Z",
            "license": { "key": "mit", "spdx_id": "MIT" }
        })),
    );
    let meta = host::metadata("https://github.com/acme/demo").await?;
    http.assert_sent(|request| request.url() == "https://api.github.com/repos/acme/demo");
    assert_eq!(
        meta,
        RepoMeta {
            description: Some("A demo library.".into()),
            stars: Some(1200),
            default_branch: Some("trunk".into()),
            license: Some("MIT".into()),
            created_at: Some("2015-01-02T03:04:05Z".parse()?),
            ..RepoMeta::default()
        }
    );

    let _http = client::fake().with(
        "api.github.com/repos/acme/other",
        json_body(json!({ "description": null, "stargazers_count": 3, "license": { "spdx_id": "NOASSERTION" } })),
    );
    let meta = host::metadata("https://github.com/acme/other.git").await?;
    assert_eq!((meta.description, meta.license, meta.stars), (None, None, Some(3)));
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn metadata_reads_archived(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with(
        "api.github.com/repos/acme/demo",
        json_body(json!({ "stargazers_count": 1, "size": 2048, "archived": true, "license": null })),
    );
    let meta = host::metadata("https://github.com/acme/demo").await?;
    assert_eq!((meta.archived, meta.license), (true, None));

    let _http = client::fake().with(
        "api.github.com/repos/acme/demo",
        json_body(json!({ "stargazers_count": 1 })),
    );
    let meta = host::metadata("https://github.com/acme/demo").await?;
    assert!(!meta.archived);
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn metadata_gitlab(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "gitlab.com/api/v4/projects/acme%2Fdemo?license=true",
        json_body(json!({
            "description": "GitLab demo.",
            "star_count": 7,
            "default_branch": "main",
            "license": { "key": "apache-2.0", "name": "Apache License 2.0" }
        })),
    );
    let meta = host::metadata("https://gitlab.com/acme/demo").await?;
    http.assert_sent(|request| request.url() == "https://gitlab.com/api/v4/projects/acme%2Fdemo?license=true");
    assert_eq!(
        meta,
        RepoMeta {
            description: Some("GitLab demo.".into()),
            stars: Some(7),
            default_branch: Some("main".into()),
            license: Some("Apache-2.0".into()),
            ..RepoMeta::default()
        }
    );
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn metadata_bitbucket(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "api.bitbucket.org/2.0/repositories/acme/demo",
        json_body(json!({ "description": "", "mainbranch": { "name": "master", "type": "branch" } })),
    );
    let meta = host::metadata("https://bitbucket.org/acme/demo").await?;
    http.assert_sent(|request| request.url() == "https://api.bitbucket.org/2.0/repositories/acme/demo");
    assert_eq!(
        meta,
        RepoMeta {
            description: None,
            stars: None,
            default_branch: Some("master".into()),
            license: None,
            ..RepoMeta::default()
        }
    );
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn metadata_other_sends_no_request(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    for url in [
        "https://git.example.com/acme/demo",
        "https://github.com/acme",
        "file:///tmp/x.git",
    ] {
        assert_eq!(host::metadata(url).await?, RepoMeta::default(), "{url}");
    }
    http.assert_sent_count(0);
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn metadata_failure_is_a_warning_not_an_error(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("api.github.com/repos/acme/broken", 500).with(
        "api.github.com/repos/acme/huge",
        client::response().body(format!("{{\"description\": \"{}\"}}", noise(2_000_000))),
    );
    let mut library = create!(Library::factory() {
        slug: "/acme/broken",
        description: "Kept.",
        stars: 5,
        license: "MIT",
    })
    .await?;
    for name in ["broken", "huge"] {
        let result = host::metadata(&format!("https://github.com/acme/{name}")).await;
        assert!(result.is_err(), "{name}");
        let warning = pipeline::apply_metadata(&mut library, result);
        assert_eq!(warning.as_deref(), Some("could not fetch repository metadata"));
    }
    assert_eq!((library.description.as_str(), library.stars), ("Kept.", Some(5)));
    assert_eq!(library.license.as_deref(), Some("MIT"), "the last licence found stands");

    let meta = RepoMeta {
        description: Some("From the API.".into()),
        stars: Some(9),
        default_branch: Some("trunk".into()),
        license: Some("MIT".into()),
        created_at: Some("2015-01-02T03:04:05Z".parse()?),
        ..RepoMeta::default()
    };
    assert_eq!(pipeline::apply_metadata(&mut library, Ok(meta.clone())), None);
    assert_eq!(library.description, "Kept.", "an existing description stays");
    assert_eq!(library.stars, Some(9));
    assert_eq!(library.repo_created_at, meta.created_at);
    assert_eq!(library.default_branch.as_deref(), Some("trunk"));
    library.description = String::new();
    pipeline::apply_metadata(&mut library, Ok(meta));
    assert_eq!(library.description, "From the API.");
    pipeline::apply_metadata(&mut library, Ok(RepoMeta::default()));
    assert_eq!(library.license, None, "the host's licence is read anew");
    Ok(())
}

/// A scratch directory holding a `LICENSE` with `text`, removed on drop.
struct LicenseDir(PathBuf);

impl LicenseDir {
    fn with(text: &str) -> LicenseDir {
        let dir = std::env::temp_dir()
            .join("context9-license")
            .join(laravel::str::ulid().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("LICENSE"), text).unwrap();
        LicenseDir(dir)
    }
}

impl Drop for LicenseDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The licence of pgvector, whose repository GitHub reports as `NOASSERTION`.
const POSTGRESQL: &str = "PostgreSQL License\n\nCopyright (c) 2021-2026 Andrew Kane\n\nPermission to use, copy, modify, and distribute this software and its documentation for any purpose, without fee, and without a written agreement is hereby granted, provided that the above copyright notice and this paragraph and the following two paragraphs appear in all copies.\n\nIN NO EVENT SHALL THE AUTHOR BE LIABLE TO ANY PARTY FOR DIRECT, INDIRECT, SPECIAL, INCIDENTAL, OR CONSEQUENTIAL DAMAGES";

#[test]
fn licenses_are_told_apart_by_their_first_phrase() {
    let apache = "Apache License\nVersion 2.0, January 2004\nhttp://www.apache.org/licenses/\n\nTERMS AND CONDITIONS";
    for (text, expected) in [
        (MIT.to_owned(), Some("MIT")),
        (apache.to_owned(), Some("Apache-2.0")),
        (format!("{apache}\n\nThird-party notices:\n\n{MIT}"), Some("Apache-2.0")),
        (format!("Bundled code:\n{MIT}\n\n{apache}"), Some("MIT")),
        (
            "GNU LESSER GENERAL PUBLIC LICENSE\nVersion 3, 29 June 2007\n\nThis version of the GNU Lesser General Public License incorporates the terms and conditions of version 3 of the GNU General Public License".to_owned(),
            Some("LGPL-3.0-only"),
        ),
        (
            "GNU LESSER GENERAL PUBLIC LICENSE\nVersion 2.1, February 1999\n\n[This is the first released version of the Lesser GPL. It also counts as the successor of the GNU Library Public License, version 2, hence the version number 2.1.]\n\nthe GNU General Public License".to_owned(),
            Some("LGPL-2.1-only"),
        ),
        (
            "GNU AFFERO GENERAL PUBLIC LICENSE\nVersion 3, 19 November 2007\n\nthe GNU General Public License".to_owned(),
            Some("AGPL-3.0-only"),
        ),
        (
            "GNU GENERAL PUBLIC LICENSE\nVersion 2, June 1991\n\nor (at your option) any later version.".to_owned(),
            Some("GPL-2.0-only"),
        ),
        ("GNU GENERAL PUBLIC LICENSE\nVersion 3, 29 June 2007".to_owned(), Some("GPL-3.0-only")),
        (
            "Boost Software License - Version 1.0 - August 17th, 2003\n\nPermission is hereby granted, free of charge, to any person".to_owned(),
            Some("BSL-1.0"),
        ),
        (
            "Copyright (c) X\n\nRedistribution and use in source and binary forms, with or without modification, are permitted. Neither the name of the copyright holder".to_owned(),
            Some("BSD-3-Clause"),
        ),
        (
            "Copyright (c) X\n\nRedistribution and use in source and binary forms, with or without modification, are permitted.".to_owned(),
            Some("BSD-2-Clause"),
        ),
        (
            "ISC License\n\nPermission to use, copy, modify, and/or distribute this software for any purpose".to_owned(),
            Some("ISC"),
        ),
        ("Mozilla Public License Version 2.0".to_owned(), Some("MPL-2.0")),
        (POSTGRESQL.to_owned(), Some("PostgreSQL")),
        (
            "Eclipse Public License - v 2.0\n\nTHE ACCOMPANYING PROGRAM IS PROVIDED UNDER THE TERMS OF THIS ECLIPSE PUBLIC LICENSE".to_owned(),
            Some("EPL-2.0"),
        ),
        (
            "Copyright (c) X\n\nThis software is provided 'as-is', without any express or implied warranty. In no event will the authors be held liable for any damages. 2. Altered source versions must be plainly marked as such".to_owned(),
            Some("Zlib"),
        ),
        ("Artistic License 2.0\n\nCopyright (c) 2000-2006, The Perl Foundation.".to_owned(), Some("Artistic-2.0")),
        ("All rights reserved.".to_owned(), None),
    ] {
        let dir = LicenseDir::with(&text);
        assert_eq!(license::detect(&dir.0).as_deref(), expected, "{text}");
    }
}

#[laravel::test]
async fn resolve_ref_matches_exact_refs(_app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[("docs/a.md", "# A\n\nThe main branch.\n")]);
    let feature = repo.branch("feature/main", &[("docs/a.md", "# A\n\nThe feature branch.\n")]);
    let tag = repo.annotated_tag("v1");
    let main = repo.head();
    assert_ne!(tag, main);

    assert_eq!(
        git::resolve_ref(&repo.url(), Some("main")).await?,
        (main.clone(), "main".to_owned())
    );
    assert_eq!(git::resolve_ref(&repo.url(), Some("feature/main")).await?.0, feature);
    assert_eq!(
        git::resolve_ref(&repo.url(), Some("v1")).await?.0,
        main,
        "the commit, not the tag object"
    );
    for name in ["feat", "ma", "in"] {
        let error = git::resolve_ref(&repo.url(), Some(name)).await.expect_err(name);
        assert!(error.to_string().contains("not found"), "{name}: {error}");
    }
    Ok(())
}

#[laravel::test]
async fn register_accepts_gitlab_and_bitbucket_and_rejects_subgroups_and_clashes(
    _app: Application,
) -> laravel::Result<()> {
    let gitlab = register::register(LibraryKind::Git, "https://gitlab.com/Acme/Demo", None, None)
        .await
        .expect("gitlab");
    assert_eq!(gitlab.library.slug, "/gitlab.com/acme~demo");
    assert_eq!(gitlab.library.repo_url, "https://gitlab.com/Acme/Demo");

    let bitbucket = register::register(LibraryKind::Git, "https://bitbucket.org/team/tool.git", None, None)
        .await
        .expect("bitbucket");
    assert_eq!(bitbucket.library.slug, "/bitbucket.org/team~tool");
    let other = register::register(LibraryKind::Git, "https://git.example.com/org/lib", None, None)
        .await
        .expect("other host");
    assert_eq!(other.library.repo_url, "https://git.example.com/org/lib");
    let github = register::register(LibraryKind::Git, "https://github.com/acme/demo", None, None)
        .await
        .expect("github has its own namespace");
    assert_eq!(github.library.slug, "/acme/demo");

    assert!(matches!(
        register::register(LibraryKind::Git, "https://gitlab.com/group/sub/project", None, None).await,
        Err(RegisterError::Invalid(_))
    ));
    match register::register(LibraryKind::Git, "https://www.gitlab.com/acme/demo", None, None).await {
        Err(RegisterError::Invalid(message)) => {
            assert!(
                message.contains("/gitlab.com/acme~demo is taken by https://gitlab.com/Acme/Demo"),
                "{message}"
            );
        }
        other => panic!(
            "expected a clash, got {:?}",
            other.map(|registered| registered.library.slug)
        ),
    }
    assert!(matches!(
        register::register(LibraryKind::Git, "https://gitlab.com/Acme/Demo", None, None).await,
        Err(RegisterError::Exists(slug)) if slug == "/gitlab.com/acme~demo"
    ));
    Ok(())
}
