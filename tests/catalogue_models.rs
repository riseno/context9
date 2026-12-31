use app::models::{Candidate, CandidateStatus, Counter, FeedCursor, Library, LibraryPackage, LibraryVersion};
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::date;
use serde_json::json;

#[laravel::test]
async fn models_round_trip(_app: Application) -> laravel::Result<()> {
    let library = Library::factory().create().await?;
    let other = Library::factory().create().await?;
    assert_eq!((library.out_of_list_runs, library.quiet_since), (0, None));
    let version = create!(LibraryVersion::factory() { library_id: library.id }).await?;
    assert_eq!((version.docs_oid, version.scanned_at), (None, None));

    let package = create!(LibraryPackage {
        library_id: library.id,
        registry: "npm",
        name: "@acme/a",
    })
    .await?;
    create!(LibraryPackage {
        library_id: other.id,
        registry: "npm",
        name: "@acme/a",
    })
    .await?;
    let duplicate = create!(LibraryPackage {
        library_id: library.id,
        registry: "npm",
        name: "@acme/a",
    })
    .await;
    assert!(duplicate.is_err(), "a library names a package once");
    let found = LibraryPackage::find(package.id).await?.expect("the package");
    assert_eq!((found.name.as_str(), found.last_seen_version), ("@acme/a", None));

    create!(FeedCursor { feed: "npm" }).await?;
    let cursor = FeedCursor::find("npm".to_owned()).await?.expect("the cursor");
    assert_eq!((cursor.cursor, cursor.etag, cursor.failures), (None, None, 0));

    create!(Candidate {
        repo: "acme/widgets",
        registries: json!([{ "registry": "npm", "name": "@acme/a", "rank": 3 }]),
        license: "MIT",
        stars: 1200,
        sort_key: 1.5,
        status: CandidateStatus::Found,
        decided_at: Timestamp::now(),
    })
    .await?;
    let candidate = Candidate::find("acme/widgets".to_owned())
        .await?
        .expect("the candidate");
    assert_eq!((candidate.status, candidate.sort_key), (CandidateStatus::Found, 1.5));
    assert_eq!(candidate.registries[0]["rank"], 3);
    assert_eq!((candidate.reason, candidate.retry_after), (None, None));

    let day = date(2026, 12, 30);
    for name in ["remote_check", "feed_pull"] {
        create!(Counter { day, name, count: 2 }).await?;
    }
    assert!(
        create!(Counter {
            day,
            name: "feed_pull",
            count: 1
        })
        .await
        .is_err(),
        "one row a day"
    );
    let counted = Counter::query().filter(Counter::day.eq(day)).get().await?;
    assert_eq!(counted.iter().map(|counter| counter.count).sum::<i64>(), 4);

    let library_id = library.id;
    library.delete().await?;
    assert_eq!(
        LibraryPackage::query()
            .filter(LibraryPackage::library_id.eq(library_id))
            .count()
            .await?,
        0
    );
    assert_eq!(LibraryPackage::query().count().await?, 1);
    Ok(())
}

/// Deleting a library, and the refresh's per-library lookup, would read the whole table without it.
#[laravel::test]
async fn library_packages_is_indexed_by_library(_app: Application) -> laravel::Result<()> {
    let indexed = db::query!(
        "SELECT COUNT(*) FROM pg_indexes
         WHERE tablename = 'library_packages' AND indexdef LIKE '%(library_id)'"
    )
    .scalar::<i64>()
    .await?;
    assert_eq!(indexed, Some(1));
    Ok(())
}
