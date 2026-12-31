mod support;

use app::models::{FoundVia, Library, LibraryState, LibraryVersion, VersionState};
use app::observability::ops;
use app::retrieval::trust::{self, Inputs};
use app::retrieval::{self, DEFAULT_SEARCH_LIMIT};
use app::workflows::IndexLibraryVersion;
use context9_core::{format_search_results, reputation};
use laravel::db;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use support::git::Repo;
use support::{MIT, fake_embeddings};

fn unknown() -> Inputs {
    Inputs {
        stars: None,
        found_via: FoundVia::Search,
        last_indexed_days: None,
        repo_age_days: None,
        snippets: 0,
        ratings: 0,
        mean_rating: 0.0,
    }
}

fn score(inputs: Inputs) -> f64 {
    let score = trust::score(&inputs);
    assert!((0.0..=10.0).contains(&score), "{inputs:?} scores {score}");
    score
}

#[test]
fn score_properties() {
    for inputs in [
        unknown(),
        Inputs {
            stars: Some(0),
            snippets: i64::MAX,
            ..unknown()
        },
        Inputs {
            stars: Some(i64::MAX),
            snippets: -1,
            last_indexed_days: Some(-3.0),
            ..unknown()
        },
        Inputs {
            ratings: 10_000,
            mean_rating: 0.0,
            ..unknown()
        },
        Inputs {
            ratings: 10_000,
            mean_rating: 5.0,
            ..unknown()
        },
        Inputs {
            ratings: 10_000,
            mean_rating: f64::NAN,
            last_indexed_days: Some(f64::NAN),
            ..unknown()
        },
    ] {
        score(inputs);
    }

    let fresh = |days| Inputs {
        last_indexed_days: Some(days),
        ..unknown()
    };
    assert!(
        score(Inputs {
            stars: Some(10),
            ..unknown()
        }) < score(Inputs {
            stars: Some(1000),
            ..unknown()
        })
    );
    assert!(
        score(Inputs {
            snippets: 10,
            ..unknown()
        }) < score(Inputs {
            snippets: 500,
            ..unknown()
        })
    );
    assert!(score(fresh(400.0)) < score(fresh(100.0)));
    assert!(score(fresh(100.0)) <= score(fresh(10.0)));
    for named in [FoundVia::Operator, FoundVia::Registry] {
        for found in [FoundVia::Search, FoundVia::Id] {
            assert!(
                score(Inputs {
                    found_via: named,
                    ..unknown()
                }) > score(Inputs {
                    found_via: found,
                    ..unknown()
                })
            );
        }
    }
    let rated = |ratings| Inputs {
        ratings,
        mean_rating: 1.0,
        ..unknown()
    };
    assert_eq!(score(rated(4)), score(unknown()));
    assert!(score(rated(50)) < score(unknown()));
}

/// Bought stars, a flood of short sections, fresh pushes and the owner's own
/// ratings no longer outscore an older, more starred library.
#[test]
fn what_an_owner_can_set_does_not_outscore_what_they_cannot() {
    let squatter = Inputs {
        stars: Some(100),
        found_via: FoundVia::Registry,
        last_indexed_days: Some(1.0),
        repo_age_days: Some(30.0),
        snippets: 1000,
        ratings: 60,
        mean_rating: 5.0,
    };
    let real = Inputs {
        stars: Some(500),
        found_via: FoundVia::Registry,
        last_indexed_days: Some(365.0),
        repo_age_days: Some(5.0 * 365.0),
        snippets: 50,
        ratings: 60,
        mean_rating: 0.0,
    };

    assert!(
        score(squatter) < score(real),
        "{} against {}",
        score(squatter),
        score(real)
    );
    assert_eq!(reputation(Some(trust::score(&squatter))), "Low");
    let flooded = Inputs {
        stars: Some(0),
        found_via: FoundVia::Registry,
        last_indexed_days: Some(1.0),
        snippets: 1000,
        ..unknown()
    };
    assert_eq!(reputation(Some(trust::score(&flooded))), "Low", "{}", score(flooded));
}

/// Provenance, freshness and ratings, the inputs an owner can move, are worth one point together.
#[test]
fn owner_inputs_are_worth_one_point() {
    let best = Inputs {
        found_via: FoundVia::Registry,
        last_indexed_days: Some(0.0),
        ratings: 1000,
        mean_rating: 5.0,
        ..unknown()
    };
    let worst = Inputs {
        found_via: FoundVia::Search,
        last_indexed_days: Some(730.0),
        ratings: 1000,
        mean_rating: 0.0,
        ..unknown()
    };

    let moved = score(best) - score(worst);
    assert!((0.9..=1.0).contains(&moved), "{moved}");
}

#[test]
fn age_counts_and_snippets_are_full_at_fifty() {
    let aged = |days: f64| Inputs {
        repo_age_days: Some(days),
        ..unknown()
    };
    assert!(score(aged(30.0)) < score(aged(365.0)));
    assert!(score(aged(365.0)) < score(aged(3.0 * 365.0)));
    assert_eq!(score(aged(3.0 * 365.0)), score(aged(10.0 * 365.0)));
    let snippets = |snippets: i64| Inputs { snippets, ..unknown() };
    assert!(score(snippets(5)) < score(snippets(50)));
    assert_eq!(score(snippets(50)), score(snippets(10_000)));
}

#[laravel::test]
async fn recompute_reads_the_repository_age(_app: Application) -> laravel::Result<()> {
    let mut scores = Vec::new();
    for created in ["2012-01-01T00:00:00Z", "2026-12-01T00:00:00Z"] {
        let library = create!(Library::factory() {
            stars: 500,
            repo_created_at: created.parse::<laravel::time::Timestamp>()?,
        })
        .await?;
        scores.push(trust::recompute(library.id).await?);
    }

    assert!(scores[0] > scores[1], "{scores:?}");
    Ok(())
}

#[test]
fn classes() {
    let operator = Inputs {
        stars: Some(70_000),
        found_via: FoundVia::Operator,
        last_indexed_days: Some(1.0),
        snippets: 400,
        ..unknown()
    };
    let registry = Inputs {
        stars: Some(150),
        found_via: FoundVia::Registry,
        last_indexed_days: Some(100.0),
        snippets: 40,
        ..unknown()
    };
    let searched = Inputs {
        stars: Some(3),
        found_via: FoundVia::Search,
        last_indexed_days: Some(500.0),
        snippets: 20,
        ..unknown()
    };

    assert_eq!(reputation(Some(trust::score(&operator))), "High");
    assert_eq!(reputation(Some(trust::score(&registry))), "Medium");
    assert_eq!(reputation(Some(trust::score(&searched))), "Low");
    for stars in [None, Some(0), Some(5), Some(1_000_000)] {
        for snippets in [0, 1, 10_000] {
            let inputs = Inputs {
                stars,
                snippets,
                ..unknown()
            };
            assert_ne!(reputation(Some(trust::score(&inputs))), "Unknown", "{inputs:?}");
        }
    }
    assert_eq!(reputation(None), "Unknown");
}

#[laravel::test]
async fn finalize_stores_the_score(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("README.md", "# Demo\n\nDemo is a library for routing docs.\n"),
        (
            "docs/routing.md",
            "# Routing\n\nDefine routes with handlers.\n\n```rust\nroute.get(\"/\", home);\n```\n",
        ),
        ("LICENSE", MIT),
    ]);
    let library = create!(Library::factory() { repo_url: repo.url() }).await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let score = Library::find_or_fail(library.id)
        .await?
        .trust_score
        .expect("a trust score");
    assert!((0.0..=10.0).contains(&score), "{score}");
    Ok(())
}

#[laravel::test]
async fn search_results_carry_a_class(_app: Application) -> laravel::Result<()> {
    let mut library = create!(Library::factory() {
        slug: "/acme/demo",
        title: "demo",
        stars: 120,
        state: LibraryState::Active,
        last_indexed_at: laravel::now(),
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 30,
    })
    .await?;
    trust::recompute(library.id).await?;
    let text = || async {
        Ok::<_, laravel::Error>(format_search_results(
            &retrieval::resolve_libraries("demo", "routing", DEFAULT_SEARCH_LIMIT).await?,
        ))
    };

    let unscored = text().await?;
    assert!(
        ["High", "Medium", "Low"]
            .iter()
            .any(|class| unscored.contains(&format!("- Source Reputation: {class}"))),
        "{unscored}"
    );
    assert!(!unscored.contains("Benchmark Score"), "{unscored}");

    update!(library { benchmark_score: 0.81 }).await?;
    assert!(text().await?.contains("- Benchmark Score: 0.81"));
    Ok(())
}

/// One library removed mid-run left every later one unscored until the next day.
#[laravel::test]
async fn recompute_all_continues_past_a_failing_library(_app: Application) -> laravel::Result<()> {
    for slug in ["/acme/first", "/acme/middle", "/acme/last"] {
        create!(Library::factory() { slug, stars: 500 }).await?;
    }
    db::query!(
        "CREATE FUNCTION delete_middle() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN DELETE FROM libraries WHERE slug = '/acme/middle'; RETURN NULL; END $$"
    )
    .statement()
    .await?;
    db::query!(
        "CREATE TRIGGER delete_middle AFTER UPDATE ON libraries FOR EACH ROW
         WHEN (NEW.slug = '/acme/first') EXECUTE FUNCTION delete_middle()"
    )
    .statement()
    .await?;

    assert_eq!(trust::recompute_all().await?, 2);
    for slug in ["/acme/first", "/acme/last"] {
        let library = Library::first_where(Library::slug.eq(slug)).await?.expect(slug);
        assert!(library.trust_score.is_some(), "{slug} is scored");
    }
    assert_eq!(
        ops::snapshot().await?.trust_failures,
        1,
        "the operator sees the one it skipped"
    );
    Ok(())
}
