mod support;

use app::ingest::register;
use app::ondemand::source::{self, Resolved, Source};
use laravel::testing::prelude::*;
use support::resolve::{self, fake_registries};

fn with_token() -> Application {
    app::testing::configure().with_env("GITHUB_TOKEN", "t").create()
}

/// The source cases of `eval/resolve.json` over the recorded registry answers: a pick is correct
/// when it is the expected repository (or there is none and none is expected), wrong when it names
/// another one, and none otherwise. A wrong pick is the failure; none is acceptable.
#[laravel::test(app = with_token)]
async fn source_cases_report_correct_wrong_none(_app: Application) -> laravel::Result<()> {
    let (mut correct, mut wrong, mut none) = (Vec::new(), Vec::new(), Vec::new());
    let mut github_calls = Vec::new();
    for case in resolve::cases(&["source"]) {
        let http = fake_registries(&case.name);
        let picked = match source::resolve(&case.name).await? {
            Resolved::Found(Source::Git { clone_url, .. }) => Some(register::parse_repo(&clone_url)?.slug),
            Resolved::Found(Source::Llmstxt { url }) => Some(url),
            Resolved::Unknown | Resolved::Unanswered => None,
        };
        let calls = http
            .sent()
            .iter()
            .filter(|request| request.url().starts_with("https://api.github.com/"))
            .count();
        github_calls.push(format!("{} {calls}", case.name));
        match (picked, case.expect.as_deref()) {
            (picked, expected) if picked.as_deref() == expected => correct.push(case.name),
            (Some(picked), _) => wrong.push(format!("{} → {picked}", case.name)),
            (None, _) => none.push(case.name),
        }
    }
    println!(
        "source: {} correct, {} wrong {wrong:?}, {} none {none:?}",
        correct.len(),
        wrong.len(),
        none.len()
    );
    println!("GitHub calls per name: {}", github_calls.join(", "));
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(correct.len() >= resolve::baseline().source_correct, "{none:?}");
    Ok(())
}
