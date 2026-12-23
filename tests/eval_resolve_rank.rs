mod support;

use app::models::{Library, LibraryOrigin, LibraryState, LibraryVersion, VersionState};
use app::retrieval;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use support::resolve;

async fn seed() -> laravel::Result<()> {
    for seeded in resolve::index() {
        let origin = match seeded.origin.as_str() {
            "on_demand" => LibraryOrigin::OnDemand,
            _ => LibraryOrigin::Operator,
        };
        let indexed = laravel::now().minus(seeded.indexed_days_ago.days()).timestamp();
        let library = create!(Library::factory() {
            slug: seeded.slug.as_str(),
            title: seeded.title.as_str(),
            stars: seeded.stars,
            origin,
            state: LibraryState::Active,
            last_indexed_at: indexed,
        })
        .await?;
        create!(LibraryVersion::factory() {
            library: &library,
            state: VersionState::Finalized,
            generation: 1,
            total_snippets: seeded.snippets,
            indexed_at: indexed,
        })
        .await?;
    }
    Ok(())
}

/// The ranking cases of `eval/resolve.json` against `eval/resolve-index.json`: how often the
/// expected library is listed first.
#[laravel::test]
async fn ranking_cases_report_top1(_app: Application) -> laravel::Result<()> {
    seed().await?;
    let cases = resolve::cases(&["ranking", "operator-vs-ondemand"]);
    let mut failing = Vec::new();
    for case in &cases {
        let results = retrieval::resolve_libraries(&case.name, &case.query, 10).await?;
        let first = results.first().map(|result| result.id.as_str());
        if first != case.expect.as_deref() {
            failing.push(format!("{} ({}): {first:?}", case.name, case.group));
        }
    }
    let top1 = cases.len() - failing.len();
    println!("resolve_top1 = {top1}/{}; first is wrong for: {failing:?}", cases.len());
    assert!(top1 >= resolve::baseline().rank_top1, "{failing:?}");
    Ok(())
}
