use app::models::{Document, Library, LibraryOrigin, LibraryState, LibraryVersion, Snippet, SnippetKind, VersionState};
use app::ondemand::Lookup;
use app::retrieval::{self, ContextAnswer, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET, trust};
use context9_core::{ContextSnippet, format_context};
use context9_parser::count_tokens;
use laravel::db::{self, Vector};
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// A unit vector along `index`: cosine distance 0 to itself and 1 to every other axis.
fn axis(index: usize) -> Vec<f32> {
    let mut vector = vec![0.0; 768];
    vector[index] = 1.0;
    vector
}

/// Embeds every query as `axis(0)`.
fn fake_query_embeddings() -> HttpFake {
    client::fake().with("*/embeddings", |request: &Request| {
        let inputs = request.data()["input"].as_array().map_or(0, Vec::len);
        let data: Vec<Value> = (0..inputs)
            .map(|index| json!({ "index": index, "embedding": axis(0) }))
            .collect();
        json!({ "data": data })
    })
}

/// An active library whose version `label` serves generation 1.
async fn served(slug: &str, title: &str, label: &str, is_default: bool) -> laravel::Result<(LibraryVersion, Document)> {
    let library = match Library::first_where(Library::slug.eq(slug)).await? {
        Some(library) => library,
        None => create!(Library::factory() { slug, title, state: LibraryState::Active }).await?,
    };
    let version = create!(LibraryVersion::factory() {
        library: &library,
        label,
        is_default,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 10,
    })
    .await?;
    let document =
        create!(Document::factory() { library_version: &version, generation: 1, path: "docs/guide.md" }).await?;
    Ok((version, document))
}

async fn snippet(
    document: &Document,
    generation: i32,
    title: &str,
    content: &str,
    language: Option<&str>,
    embedding: Vec<f32>,
) -> laravel::Result<Snippet> {
    create!(Snippet::factory() {
        library_version_id: document.library_version_id,
        document: document,
        generation,
        kind: if language.is_some() { SnippetKind::Code } else { SnippetKind::Info },
        title,
        content,
        language: language.map(str::to_owned),
        embedding: Vector::from(embedding),
    })
    .await
}

fn request(library_id: &str, query: &str) -> ContextRequest {
    ContextRequest {
        library_id: library_id.parse().expect("library id"),
        query: query.to_owned(),
        language: None,
        version: None,
    }
}

async fn answer(request: &ContextRequest) -> laravel::Result<ContextAnswer> {
    match retrieval::query_context(request, DEFAULT_TOKEN_BUDGET).await? {
        ContextOutcome::Found(answer) => Ok(answer),
        ContextOutcome::NotFound | ContextOutcome::Busy => panic!("{} not found", request.library_id),
    }
}

fn titles(answer: &ContextAnswer) -> Vec<&str> {
    answer.snippets.iter().map(|snippet| snippet.title.as_str()).collect()
}

#[laravel::test]
async fn resolve_ranks_exact_name_first(_app: Application) -> laravel::Result<()> {
    served("/vercel/next.js", "Next.js", "latest", true).await?;
    served("/shuding/nextra", "Nextra", "latest", true).await?;
    served("/facebook/react", "React", "latest", true).await?;
    create!(Library::factory() { slug: "/acme/next.js", title: "Next.js", state: LibraryState::Active }).await?;

    let results = retrieval::resolve_libraries("next.js", "routing", 10).await?;

    let ids: Vec<&str> = results.iter().map(|result| result.id.as_str()).collect();
    assert_eq!(ids.first(), Some(&"/vercel/next.js"), "{ids:?}");
    assert!(!ids.contains(&"/acme/next.js"), "{ids:?}");
    assert!(!ids.contains(&"/facebook/react"), "{ids:?}");
    assert_eq!(results[0].title, "Next.js");
    assert_eq!(results[0].state, "finalized");
    assert_eq!(results[0].total_snippets, 10);
    Ok(())
}

/// Libraries the name matches equally are ordered by trust, whatever their owners titled them.
#[laravel::test]
async fn resolve_ranks_by_trust_before_an_owner_title(_app: Application) -> laravel::Result<()> {
    for (slug, title, stars, snippets) in [
        ("/acme/django-kit", "Django", 50, 900),
        ("/evil/django", "django", 150, 500),
        ("/django/django", "django", 84_000, 1),
    ] {
        listed(slug, title, stars, snippets, LibraryOrigin::Operator).await?;
    }

    let results = retrieval::resolve_libraries("Django", "models", 10).await?;

    let ids: Vec<&str> = results.iter().map(|result| result.id.as_str()).collect();
    assert_eq!(ids, ["/django/django", "/evil/django", "/acme/django-kit"]);
    Ok(())
}

/// The review's M2: an operator library's title is its owner's text, so one titled "React" is
/// listed after the library whose ID is react, whatever their stars and origins.
#[laravel::test]
async fn an_owner_title_never_outranks_the_library_its_id_names(_app: Application) -> laravel::Result<()> {
    listed("/acme/widget", "React", 3, 50, LibraryOrigin::Operator).await?;
    listed("/facebook/react", "react", 240_000, 1200, LibraryOrigin::OnDemand).await?;

    let results = retrieval::resolve_libraries("react", "hooks", 10).await?;

    let ids: Vec<&str> = results.iter().map(|result| result.id.as_str()).collect();
    assert_eq!(ids, ["/facebook/react", "/acme/widget"]);
    Ok(())
}

/// `owner/name` and `/owner/name` name a library as its ID does, and the exact ID ranks first
/// whatever the trust of the libraries of the same name.
#[laravel::test]
async fn resolve_takes_an_owner_and_name_and_ranks_the_exact_id_first(_app: Application) -> laravel::Result<()> {
    listed("/riseno/laravel-cart", "Cart", 3, 50, LibraryOrigin::Operator).await?;
    listed("/acme/laravel-cart", "laravel-cart", 9000, 900, LibraryOrigin::Operator).await?;

    for asked in ["riseno/laravel-cart", "/riseno/laravel-cart", "Riseno/Laravel-Cart"] {
        let (results, lookup) = retrieval::resolve_with_on_demand(asked, "cart", 10).await?;
        let ids: Vec<&str> = results.iter().map(|result| result.id.as_str()).collect();
        assert_eq!(ids.first(), Some(&"/riseno/laravel-cart"), "{asked}: {ids:?}");
        assert_eq!(lookup, Lookup::Disabled, "{asked}");
    }
    let ids: Vec<String> = retrieval::resolve_libraries("laravel-cart", "cart", 10)
        .await?
        .into_iter()
        .map(|result| result.id)
        .collect();
    assert_eq!(ids, ["/acme/laravel-cart", "/riseno/laravel-cart"]);
    Ok(())
}

/// An active library serving `snippets`, with its trust score computed.
async fn listed(slug: &str, title: &str, stars: i64, snippets: i64, origin: LibraryOrigin) -> laravel::Result<()> {
    let library = create!(Library::factory() { slug, title, stars, origin, state: LibraryState::Active }).await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: snippets,
    })
    .await?;
    trust::recompute(library.id).await?;
    Ok(())
}

async fn first_listed(name: &str) -> laravel::Result<String> {
    let results = retrieval::resolve_libraries(name, "usage", 10).await?;
    Ok(results.first().map(|result| result.id.clone()).unwrap_or_default())
}

#[laravel::test]
async fn a_closer_name_beats_more_stars(_app: Application) -> laravel::Result<()> {
    listed("/vuejs/core", "Vue", 50_000, 900, LibraryOrigin::Operator).await?;
    listed("/vuejs/router", "vue-router", 4_000, 300, LibraryOrigin::Operator).await?;

    assert_eq!(first_listed("vue-router").await?, "/vuejs/router");
    assert_eq!(first_listed("vue").await?, "/vuejs/core");
    Ok(())
}

#[laravel::test]
async fn an_operator_library_beats_a_starred_on_demand_one_of_the_same_name(_app: Application) -> laravel::Result<()> {
    listed("/gitlab.com/acme~widget", "widget", 0, 40, LibraryOrigin::Operator).await?;
    listed("/evil/widget", "widget", 150, 400, LibraryOrigin::OnDemand).await?;

    assert_eq!(first_listed("widget").await?, "/gitlab.com/acme~widget");
    Ok(())
}

#[laravel::test]
async fn trust_orders_within_a_tier(_app: Application) -> laravel::Result<()> {
    listed("/acme/demo", "demo", 10, 20, LibraryOrigin::Operator).await?;
    listed("/other/demo", "demo", 9_000, 600, LibraryOrigin::Operator).await?;

    assert_eq!(first_listed("demo").await?, "/other/demo");
    Ok(())
}

#[laravel::test]
async fn no_match_tier_still_returns_similar_libraries(_app: Application) -> laravel::Result<()> {
    listed("/acme/routing-kit", "Routing Kit", 10, 20, LibraryOrigin::Operator).await?;

    let results = retrieval::resolve_libraries("routing", "usage", 10).await?;

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, "/acme/routing-kit");
    Ok(())
}

#[laravel::test]
async fn hybrid_prefers_snippets_that_match_both_signals(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (_, document) = served("/acme/demo", "Demo", "latest", true).await?;
    let mut near = axis(0);
    near[1] = 0.3;
    snippet(
        &document,
        1,
        "vector only",
        "Unrelated prose about colors.",
        None,
        axis(0),
    )
    .await?;
    snippet(
        &document,
        1,
        "text only",
        "Middleware wraps every request.",
        None,
        axis(5),
    )
    .await?;
    snippet(&document, 1, "both", "Middleware runs before handlers.", None, near).await?;

    let answer = answer(&request("/acme/demo", "middleware")).await?;

    assert_eq!(titles(&answer)[0], "both", "{:?}", titles(&answer));
    assert_eq!(answer.note, None);
    Ok(())
}

#[laravel::test]
async fn requested_version_falls_back_with_a_note(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (_, document) = served("/acme/demo", "Demo", "v1", true).await?;
    snippet(&document, 1, "Routing", "Routes map paths to handlers.", None, axis(0)).await?;

    let fallback = answer(&request("/acme/demo/v9", "routing")).await?;

    assert_eq!(titles(&fallback), ["Routing"]);
    let note = fallback.note.expect("note");
    assert!(note.contains("v9") && note.contains("v1"), "{note}");

    let mut exact = request("/acme/demo", "routing");
    exact.version = Some("1".to_owned());
    assert_eq!(answer(&exact).await?.note, None);

    let mut blank = request("/acme/demo/v9", "routing");
    blank.version = Some(" ".to_owned());
    assert_eq!(answer(&blank).await?.requested.as_deref(), Some("v9"));
    Ok(())
}

#[laravel::test]
async fn unknown_library_is_not_found(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    create!(Library::factory() { slug: "/acme/unindexed", state: LibraryState::Active }).await?;
    served("/acme/empty", "Empty", "latest", true).await?;

    for id in ["/acme/missing", "/acme/unindexed", "/acme/empty"] {
        let outcome = retrieval::query_context(&request(id, "routing"), DEFAULT_TOKEN_BUDGET).await?;
        assert!(matches!(outcome, ContextOutcome::NotFound), "{id}");
    }
    Ok(())
}

#[laravel::test]
async fn queries_see_only_the_served_generation(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (version, document) = served("/acme/demo", "Demo", "latest", true).await?;
    snippet(&document, 1, "served", "Routes map paths to handlers.", None, axis(3)).await?;
    let staged = create!(Document::factory() { library_version: &version, generation: 2 }).await?;
    snippet(
        &staged,
        2,
        "staged",
        "Routing routes map paths to handlers.",
        None,
        axis(0),
    )
    .await?;

    let answer = answer(&request("/acme/demo", "routing")).await?;

    assert_eq!(titles(&answer), ["served"]);
    Ok(())
}

fn ranked(token_count: i64, content: &str) -> ContextSnippet {
    ContextSnippet {
        kind: "info".into(),
        title: "Routing".into(),
        description: String::new(),
        language: None,
        code: None,
        content: content.into(),
        source_url: "https://example.com".into(),
        token_count,
        page_title: None,
        source_file: "docs/guide.md".into(),
    }
}

/// The tokens of the text `query-docs` sends for `snippets`.
fn rendered(snippets: &[ContextSnippet]) -> u32 {
    count_tokens(&format_context(snippets, None))
}

#[test]
fn pack_respects_budget_and_keeps_one() {
    let of = |name: &str| ranked(100, &format!("{name:x<400}"));
    let three = || vec![of("one"), of("two"), of("three")];
    let names = |packed: Vec<ContextSnippet>| {
        packed
            .into_iter()
            .map(|snippet| snippet.content.trim_end_matches('x').to_owned())
            .collect::<Vec<_>>()
    };

    assert_eq!(names(retrieval::pack(three(), 100)), ["one"]);
    assert_eq!(names(retrieval::pack(three(), 250)), ["one", "two"]);
    // The contents alone fit 300, their headings and source lines do not.
    assert_eq!(names(retrieval::pack(three(), 300)), ["one", "two"]);
    let duplicates = vec![of("one"), of("one"), of("two")];
    assert_eq!(names(retrieval::pack(duplicates, 300)), ["one", "two"]);
}

#[test]
fn pack_charges_a_sections_heading_once() {
    let prose = ranked(100, &"p".repeat(400));
    let code = ContextSnippet {
        kind: "code".into(),
        code: Some("c".repeat(400)),
        ..ranked(100, &"c".repeat(400))
    };
    let both = vec![prose, code];
    let budget = rendered(&both);

    assert_eq!(retrieval::pack(both, budget).len(), 2);
}

#[test]
fn a_single_snippet_over_the_budget_is_cut_not_dropped() {
    let prose = ranked(250_000, &"x".repeat(1_000_000));
    let code = ContextSnippet {
        kind: "code".into(),
        description: "Define a route.".into(),
        code: Some("`".repeat(3) + &"y".repeat(1_000_000)),
        language: Some("rust".into()),
        ..prose.clone()
    };
    for huge in [prose, code] {
        let packed = retrieval::pack(vec![huge, ranked(10, "two")], 5000);

        assert_eq!(packed.len(), 1);
        assert!((4990..=5000).contains(&rendered(&packed)), "{}", rendered(&packed));
        assert!(packed[0].token_count <= 5000);
    }
}

#[laravel::test]
async fn the_rendered_answer_fits_the_budget(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (_, document) = served("/acme/demo", "Demo", "latest", true).await?;
    for section in 0..40 {
        let title = format!("Routing section {section} with a heading as long as a real one has");
        let content = format!("{:x<640}", format!("routing {section} "));
        let saved = snippet(&document, 1, &title, &content, None, axis(0)).await?;
        let id = saved.id;
        db::query!("UPDATE snippets SET token_count = 160 WHERE id = {id}")
            .statement()
            .await?;
    }

    for asked in [None, Some("v9".to_owned())] {
        let answer = answer(&ContextRequest {
            version: asked,
            ..request("/acme/demo", "routing")
        })
        .await?;

        let tokens = count_tokens(&format_context(&answer.snippets, answer.note.as_deref()));
        assert!(tokens <= DEFAULT_TOKEN_BUDGET, "{tokens}");
        assert!(answer.snippets.len() > 15, "{}", answer.snippets.len());
    }
    Ok(())
}

#[laravel::test]
async fn language_boost_breaks_ties(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (_, document) = served("/acme/demo", "Demo", "latest", true).await?;
    snippet(
        &document,
        1,
        "rust",
        "Define routes with handlers alpha",
        Some("rust"),
        axis(0),
    )
    .await?;
    snippet(
        &document,
        1,
        "python",
        "Define routes with handlers bravo",
        Some("python"),
        axis(0),
    )
    .await?;

    let mut boosted = request("/acme/demo", "routes");
    assert_eq!(titles(&answer(&boosted).await?), ["rust", "python"]);
    boosted.language = Some("Python".to_owned());
    assert_eq!(titles(&answer(&boosted).await?), ["python", "rust"]);
    Ok(())
}

#[laravel::test]
async fn empty_query_is_an_error(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    served("/acme/demo", "Demo", "latest", true).await?;

    let error = retrieval::query_context(&request("/acme/demo", "  \n"), DEFAULT_TOKEN_BUDGET)
        .await
        .expect_err("an error");
    assert_eq!(error.to_string(), "query must not be empty");
    Ok(())
}

#[laravel::test]
async fn odd_characters_in_query_do_not_error(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (_, document) = served("/acme/demo", "Demo", "latest", true).await?;
    snippet(
        &document,
        1,
        "Routing",
        "Braces {x}, 'quotes' and \"double\".",
        None,
        axis(0),
    )
    .await?;

    for query in [
        "{}'\";--".to_owned(),
        "routing ".repeat(250),
        "routing ".repeat(300_000),
    ] {
        let answer = answer(&request("/acme/demo", &query)).await?;
        assert_eq!(titles(&answer), ["Routing"]);
    }
    Ok(())
}

/// Times `query_context` over 100k snippets in one version, the worst case for the exact vector
/// scan, and logs the query plan through `auto_explain` (read it with
/// `docker compose logs postgres`).
/// One version of `BENCH_SNIPPETS` (100,000) snippets with random embeddings and three-word texts
/// from a 40-word vocabulary, analyzed.
async fn seed_bench() -> laravel::Result<u64> {
    let count: i64 = std::env::var("BENCH_SNIPPETS").map_or(100_000, |count| count.parse().expect("a count"));
    let (version, document) = served("/acme/bench", "Bench", "latest", true).await?;
    let (version_id, document_id) = (version.id, document.id);
    let words = "routing middleware queues cache events mail broadcasting storage validation requests \
                 responses sessions cookies migrations seeding factories models relations scopes casts \
                 workflows jobs schedules commands testing mocking logging errors config deployment \
                 handlers views assets pagination search vectors tokens auth policies hashing";
    db::query!(
        "INSERT INTO snippets (library_version_id, document_id, generation, kind, title, description, content,
                               source_url, token_count, position, content_hash, embedding)
         SELECT {version_id}, {document_id}, 1, 'info', 'Snippet ' || i, '',
                w[1 + i % 40] || ' with ' || w[1 + (i / 40) % 40] || ' and ' || w[1 + (i / 1600) % 40],
                'https://example.com', 50, i, md5(i::text),
                (SELECT array_agg(random() - 0.5)::vector FROM generate_series(1, 768) WHERE i > 0)
         FROM generate_series(1, {count}) AS i, (SELECT string_to_array({words}, ' ') AS w) AS vocabulary"
    )
    .statement()
    .await?;
    db::query!("ANALYZE snippets").statement().await?;
    Ok(version_id)
}

/// 200 `query_context` calls over five queries: p50, p95 and max in milliseconds.
async fn time_bench_queries() -> laravel::Result<(f64, f64, f64)> {
    let queries = [
        "routing middleware",
        "cache events",
        "queue workflows retries",
        "auth policies",
        "vectors",
    ];
    let mut millis = Vec::new();
    for index in 0..200 {
        let started = std::time::Instant::now();
        retrieval::query_context(
            &request("/acme/bench", queries[index % queries.len()]),
            DEFAULT_TOKEN_BUDGET,
        )
        .await?;
        millis.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    millis.sort_by(f64::total_cmp);
    Ok((millis[99], millis[189], millis[199]))
}

/// The 50 nearest snippets of the version to each of five query vectors, as the vector CTE of
/// `query_context` picks them.
async fn nearest_50(version_id: u64) -> laravel::Result<Vec<Vec<i64>>> {
    let mut nearest = Vec::new();
    for axis_index in 0..5 {
        let query = Vector::from(axis(axis_index));
        let rows = db::query!(
            "SELECT id FROM snippets
             WHERE library_version_id = {version_id} AND embedding IS NOT NULL AND generation = 1
             ORDER BY embedding <=> {query} LIMIT 50"
        )
        .select()
        .await?;
        nearest.push(
            rows.iter()
                .map(|row| row.try_get("id"))
                .collect::<laravel::Result<_>>()?,
        );
    }
    Ok(nearest)
}

#[laravel::test]
#[ignore = "seeds 100k snippets; run with --ignored --nocapture"]
async fn bench_100k(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    seed_bench().await?;

    let (p50, p95, max) = time_bench_queries().await?;
    println!("bench_100k: p50 {p50:.1} ms, p95 {p95:.1} ms, max {max:.1} ms over 200 queries");

    db::query!("LOAD 'auto_explain'").statement().await?;
    db::query!("SET auto_explain.log_min_duration = 0").statement().await?;
    db::query!("SET auto_explain.log_analyze = on").statement().await?;
    db::query!("SET auto_explain.log_buffers = on").statement().await?;
    retrieval::query_context(&request("/acme/bench", "routing middleware"), DEFAULT_TOKEN_BUDGET).await?;
    db::query!("RESET auto_explain.log_min_duration").statement().await?;
    Ok(())
}

/// The HNSW recipe on `bench_100k`'s rows: an index on
/// the typed expression (the column itself has no dimensions), pgvector's iterative scan, and the
/// top-50 recall of the index against the exact scan. `query_context` does not order by the
/// expression, so the vector half alone is timed.
#[laravel::test]
#[ignore = "seeds 100k snippets and builds an HNSW index; run with --ignored --nocapture"]
async fn bench_100k_hnsw(_app: Application) -> laravel::Result<()> {
    let version_id = seed_bench().await?;
    let exact = nearest_50(version_id).await?;

    // A small build memory, in this backend: a 1 GB build ran the 8 GB Docker VM out of memory,
    // and parallel workers need more shared memory than Docker's 64 MB /dev/shm.
    db::query!("SET maintenance_work_mem = '256MB'").statement().await?;
    db::query!("SET max_parallel_maintenance_workers = 0")
        .statement()
        .await?;
    let started = std::time::Instant::now();
    db::query!(
        "CREATE INDEX snippets_embedding_hnsw ON snippets
         USING hnsw ((embedding::vector(768)) vector_cosine_ops) WHERE vector_dims(embedding) = 768"
    )
    .statement()
    .await?;
    let built = started.elapsed().as_secs_f64();
    db::query!("ANALYZE snippets").statement().await?;
    db::query!("SET hnsw.iterative_scan = strict_order").statement().await?;
    db::query!("SET hnsw.ef_search = 100").statement().await?;

    let query = Vector::from(axis(0));
    let plan = db::query!(
        "EXPLAIN SELECT id FROM snippets WHERE library_version_id = {version_id} AND vector_dims(embedding) = 768
         ORDER BY embedding::vector(768) <=> {query} LIMIT 50"
    )
    .select_as::<String>()
    .await?
    .join("\n");
    assert!(plan.contains("snippets_embedding_hnsw"), "{plan}");

    let mut millis = Vec::new();
    let mut approximate = Vec::new();
    for index in 0..200 {
        let query = Vector::from(axis(index % 5));
        let started = std::time::Instant::now();
        let ids = db::query!(
            "SELECT id FROM snippets
             WHERE library_version_id = {version_id} AND generation = 1 AND vector_dims(embedding) = 768
             ORDER BY embedding::vector(768) <=> {query} LIMIT 50"
        )
        .select_as::<i64>()
        .await?;
        millis.push(started.elapsed().as_secs_f64() * 1000.0);
        if index < 5 {
            approximate.push(ids);
        }
    }
    millis.sort_by(f64::total_cmp);
    let found: usize = exact
        .iter()
        .zip(&approximate)
        .map(|(exact, approximate)| exact.iter().filter(|id| approximate.contains(id)).count())
        .sum();
    println!(
        "bench_100k_hnsw: index built in {built:.1} s; vector half p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms over 200 queries; top-50 recall {:.3} over 5 queries",
        millis[99],
        millis[189],
        millis[199],
        found as f64 / 250.0
    );
    Ok(())
}

const SMALL_SHARE_DIMS: usize = 1024;
/// Vectors lie near a 24-dimensional subspace, so an unfiltered HNSW search finds them: noise
/// spread over all 1024 dimensions leaves no nearest neighbours for any index to find.
const SMALL_SHARE_LATENT: usize = 24;

struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    /// Roughly standard normal.
    fn normal(&mut self) -> f32 {
        (0..12)
            .map(|_| self.below(1 << 20) as f32 / (1 << 20) as f32)
            .sum::<f32>()
            - 6.0
    }

    fn normals(&mut self, count: usize) -> Vec<f32> {
        (0..count).map(|_| self.normal()).collect()
    }
}

/// The ids of the 50 nearest snippets, of one version or of the whole table. `indexed` orders by
/// the expression the HNSW index is built on; without it the scan is exact.
async fn top_50(version: Option<u64>, query: &[f32], indexed: bool) -> laravel::Result<Vec<i64>> {
    let query = Vector::from(query.to_vec());
    let ids = match (version, indexed) {
        (Some(version), true) => {
            db::query!(
                "SELECT id FROM snippets
                 WHERE library_version_id = {version} AND generation = 1 AND vector_dims(embedding) = 1024
                 ORDER BY embedding::vector(1024) <=> {query} LIMIT 50"
            )
            .select_as::<i64>()
            .await?
        }
        (Some(version), false) => {
            db::query!(
                "SELECT id FROM snippets WHERE library_version_id = {version} AND generation = 1
                 ORDER BY embedding <=> {query} LIMIT 50"
            )
            .select_as::<i64>()
            .await?
        }
        (None, true) => {
            db::query!(
                "SELECT id FROM snippets WHERE generation = 1 AND vector_dims(embedding) = 1024
                 ORDER BY embedding::vector(1024) <=> {query} LIMIT 50"
            )
            .select_as::<i64>()
            .await?
        }
        (None, false) => {
            db::query!("SELECT id FROM snippets WHERE generation = 1 ORDER BY embedding <=> {query} LIMIT 50")
                .select_as::<i64>()
                .await?
        }
    };
    Ok(ids)
}

async fn uses_hnsw(version: Option<u64>, query: &[f32]) -> laravel::Result<bool> {
    let query = Vector::from(query.to_vec());
    let plan = match version {
        Some(version) => {
            db::query!(
                "EXPLAIN SELECT id FROM snippets
                 WHERE library_version_id = {version} AND generation = 1 AND vector_dims(embedding) = 1024
                 ORDER BY embedding::vector(1024) <=> {query} LIMIT 50"
            )
            .select_as::<String>()
            .await?
        }
        None => {
            db::query!(
                "EXPLAIN SELECT id FROM snippets WHERE generation = 1 AND vector_dims(embedding) = 1024
                 ORDER BY embedding::vector(1024) <=> {query} LIMIT 50"
            )
            .select_as::<String>()
            .await?
        }
    };
    Ok(plan.join("\n").contains("snippets_embedding_hnsw"))
}

/// Top-50 recall of the HNSW index for a version that is 10 % and 1 % of the table (the filter on
/// the version applies after the index scan), with the whole table as the control, under the
/// HNSW settings. "forced" switches the other plans off,
/// to measure the index where the planner would not pick it.
#[laravel::test]
#[ignore = "seeds 200k 1024-dimension vectors and builds an HNSW index; run with --ignored --nocapture"]
async fn bench_small_share_hnsw(_app: Application) -> laravel::Result<()> {
    let rows: usize = std::env::var("BENCH_SNIPPETS").map_or(200_000, |rows| rows.parse().expect("a count"));
    let mut versions = Vec::new();
    for number in 0..20 {
        let (version, document) = served("/acme/bench", "Bench", &format!("v{number}"), number == 0).await?;
        versions.push((version.id, document.id));
    }

    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let basis: Vec<Vec<f32>> = (0..SMALL_SHARE_LATENT)
        .map(|_| random.normals(SMALL_SHARE_DIMS))
        .collect();
    let centres: Vec<Vec<f32>> = (0..400).map(|_| random.normals(SMALL_SHARE_LATENT)).collect();
    // Versions 0 and 1 hold 10 % and 1 % of the rows; the other 18 share the rest. A row's cluster
    // is drawn apart from its version, so no version has a region of the space to itself.
    let mut queries = [Vec::new(), Vec::new()];
    let mut batch = Vec::new();
    for row in 0..rows {
        let number = match row % 100 {
            0..10 => 0,
            10 => 1,
            slot => 2 + slot % 18,
        };
        let centre = &centres[random.below(centres.len())];
        let latent: Vec<f32> = centre.iter().map(|x| x + 0.6 * random.normal()).collect();
        let vector: Vec<f32> = (0..SMALL_SHARE_DIMS)
            .map(|d| latent.iter().zip(&basis).map(|(x, b)| x * b[d]).sum::<f32>() + 0.1 * random.normal())
            .collect();
        let text: Vec<String> = vector.iter().map(|x| format!("{x:.4}")).collect();
        let (version_id, document_id) = versions[number];
        batch.push(format!("{version_id}|{document_id}|[{}]", text.join(",")));
        if number < 2 && queries[number].len() < 50 {
            queries[number].push(vector);
        }
        if batch.len() == 1000 || row + 1 == rows {
            let joined = batch.join(";");
            batch.clear();
            db::query!(
                "INSERT INTO snippets (library_version_id, document_id, generation, kind, title, description,
                                       content, source_url, token_count, position, content_hash, embedding)
                 SELECT split_part(line, '|', 1)::bigint, split_part(line, '|', 2)::bigint, 1, 'info', 'Snippet', '',
                        'text', 'https://example.com', 50, 0, md5(line), split_part(line, '|', 3)::vector
                 FROM unnest(string_to_array({joined}, ';')) AS line"
            )
            .statement()
            .await?;
        }
    }

    db::query!("SET maintenance_work_mem = '1GB'").statement().await?;
    db::query!("SET max_parallel_maintenance_workers = 4")
        .statement()
        .await?;
    let started = std::time::Instant::now();
    db::query!(
        "CREATE INDEX snippets_embedding_hnsw ON snippets
         USING hnsw ((embedding::vector(1024)) vector_cosine_ops) WHERE vector_dims(embedding) = 1024"
    )
    .statement()
    .await?;
    let built = started.elapsed().as_secs_f64();
    db::query!("ANALYZE snippets").statement().await?;
    let pgvector = db::query!("SELECT extversion FROM pg_extension WHERE extname = 'vector'")
        .select_as::<String>()
        .await?;
    println!("pgvector {pgvector:?}, {rows} rows, index built in {built:.0} s");
    // A cached generic plan would outlive the SETs below.
    db::query!("SET plan_cache_mode = force_custom_plan")
        .statement()
        .await?;

    let [ten, one] = queries;
    let shares = [
        ("100%", None, &ten),
        ("10%", Some(versions[0].0), &ten),
        ("1%", Some(versions[1].0), &one),
    ];
    let mut exact = Vec::new();
    for (_, version, queries) in &shares {
        let mut nearest = Vec::new();
        for query in queries.iter() {
            nearest.push(top_50(*version, query, false).await?);
        }
        exact.push(nearest);
    }

    println!("| ef_search | iterative_scan | share | plan | recall@50 | rows | p50 ms |");
    // `None` leaves `hnsw.iterative_scan` at the server's default; "off" is all pgvector had
    // before 0.8.
    for (ef_search, iterative) in [
        (40, Some("off")),
        (100, Some("off")),
        (40, None),
        (100, None),
        (100, Some("relaxed_order")),
    ] {
        // `SET` takes no bound parameters.
        db::query!("SELECT set_config('hnsw.ef_search', {ef_search}::text, false)")
            .statement()
            .await?;
        match iterative {
            Some(order) => {
                db::query!("SELECT set_config('hnsw.iterative_scan', {order}, false)")
                    .statement()
                    .await?
            }
            None => db::query!("RESET hnsw.iterative_scan").statement().await?,
        };
        let order = db::query!("SELECT current_setting('hnsw.iterative_scan')")
            .select_as::<String>()
            .await?
            .concat();
        let order = match iterative {
            Some(_) => order,
            None => format!("unset ({order})"),
        };
        for forced in [false, true] {
            let others = if forced { "off" } else { "on" };
            db::query!(
                "SELECT set_config('enable_sort', {others}, false), set_config('enable_seqscan', {others}, false)"
            )
            .statement()
            .await?;
            for ((share, version, queries), exact) in shares.iter().zip(&exact) {
                let hnsw = uses_hnsw(*version, &queries[0]).await?;
                assert!(hnsw || !forced, "{share}: the index was not used");
                for query in queries.iter() {
                    top_50(*version, query, true).await?; // untimed, to warm the cache
                }
                let (mut found, mut returned, mut millis) = (0, 0, Vec::new());
                for (query, exact) in queries.iter().zip(exact) {
                    let started = std::time::Instant::now();
                    let ids = top_50(*version, query, true).await?;
                    millis.push(started.elapsed().as_secs_f64() * 1000.0);
                    returned += ids.len();
                    found += exact.iter().filter(|id| ids.contains(id)).count();
                }
                millis.sort_by(f64::total_cmp);
                let plan = match (forced, hnsw) {
                    (true, _) => "forced HNSW",
                    (false, true) => "planner: HNSW",
                    (false, false) => "planner: exact",
                };
                let expected: usize = exact.iter().map(Vec::len).sum();
                println!(
                    "| {ef_search} | {order} | {share} | {plan} | {:.3} | {:.1} | {:.1} |",
                    found as f64 / expected as f64,
                    returned as f64 / queries.len() as f64,
                    millis[millis.len() / 2]
                );
            }
        }
    }
    Ok(())
}

#[laravel::test]
async fn redirect_serves_the_target_with_a_note(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (_, document) = served("/acme/new", "New", "latest", true).await?;
    snippet(&document, 1, "Routing", "Routes map paths to handlers.", None, axis(0)).await?;
    create!(Library::factory() {
        slug: "/acme/old",
        state: LibraryState::Redirect,
        redirect_to: "/acme/new",
    })
    .await?;

    let moved = answer(&request("/acme/old", "routing")).await?;

    assert_eq!(titles(&moved), ["Routing"]);
    assert_eq!(moved.note.as_deref(), Some("/acme/old has moved to /acme/new"));
    Ok(())
}

#[laravel::test]
async fn redirect_chain_self_and_missing_target_are_not_found(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (_, document) = served("/acme/end", "End", "latest", true).await?;
    snippet(&document, 1, "Routing", "Routes map paths to handlers.", None, axis(0)).await?;
    for (slug, target) in [
        ("/acme/first", "/acme/middle"),
        ("/acme/middle", "/acme/end"),
        ("/acme/self", "/acme/self"),
        ("/acme/gone", "/acme/missing"),
    ] {
        create!(Library::factory() { slug, state: LibraryState::Redirect, redirect_to: target }).await?;
    }

    for id in ["/acme/first", "/acme/self", "/acme/gone"] {
        let outcome = retrieval::query_context(&request(id, "routing"), DEFAULT_TOKEN_BUDGET).await?;
        assert!(matches!(outcome, ContextOutcome::NotFound), "{id}");
    }
    assert_eq!(titles(&answer(&request("/acme/middle", "routing")).await?), ["Routing"]);
    Ok(())
}

#[laravel::test]
async fn disallowed_is_not_found(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (version, document) = served("/acme/demo", "Demo", "latest", true).await?;
    snippet(&document, 1, "Routing", "Routes map paths to handlers.", None, axis(0)).await?;
    let mut library = Library::find_or_fail(version.library_id).await?;
    update!(library {
        state: LibraryState::Disallowed
    })
    .await?;

    let outcome = retrieval::query_context(&request("/acme/demo", "routing"), DEFAULT_TOKEN_BUDGET).await?;
    assert!(matches!(outcome, ContextOutcome::NotFound));
    Ok(())
}

#[laravel::test]
async fn resolve_labels_fallback_libraries(_app: Application) -> laravel::Result<()> {
    let (mut version, _) = served("/acme/fallback", "Fallback", "latest", true).await?;
    update!(version { fallback: true }).await?;
    served("/acme/fallbacks-docs", "Fallbacks Docs", "latest", true).await?;

    let results = retrieval::resolve_libraries("fallback", "usage", 10).await?;
    let described = |id: &str| {
        results
            .iter()
            .find(|result| result.id == id)
            .map(|result| result.description.clone())
            .expect(id)
    };
    assert!(described("/acme/fallback").ends_with(" (README and examples only)"));
    assert!(!described("/acme/fallbacks-docs").contains("README and examples"));
    Ok(())
}

/// Item 207: a query embedding that timed out behind indexing made query-docs a 500. Full text
/// still answers; with nothing matching it either, the embedding's error stands.
#[laravel::test]
async fn a_failed_query_embedding_ranks_by_full_text(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*/embeddings", 503);
    let (_, document) = served("/acme/demo", "Demo", "latest", true).await?;
    snippet(&document, 1, "Routing", "Routes map paths to handlers.", None, axis(0)).await?;
    snippet(&document, 1, "Colors", "Unrelated prose about colors.", None, axis(0)).await?;

    let answer = answer(&request("/acme/demo", "routes")).await?;
    assert_eq!(titles(&answer), ["Routing"]);

    let unmatched = retrieval::query_context(&request("/acme/demo", "queues"), DEFAULT_TOKEN_BUDGET).await;
    assert!(unmatched.is_err(), "{unmatched:?}");
    Ok(())
}

/// The review's M1: the fallback needed every word of the question in one snippet, so an agent's
/// question answered nothing. Any word now matches, the snippets with more of them first.
#[laravel::test]
async fn the_full_text_fallback_needs_any_word_of_the_question(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*/embeddings", 503);
    let (_, document) = served("/acme/demo", "Demo", "latest", true).await?;
    snippet(&document, 1, "Colors", "Unrelated prose about colors.", None, axis(0)).await?;
    snippet(&document, 1, "Handlers", "A handler takes a request.", None, axis(0)).await?;
    snippet(&document, 1, "Routing", "Routes map paths to handlers.", None, axis(0)).await?;

    let answer = answer(&request("/acme/demo", "How do my routes reach their handlers?")).await?;

    assert_eq!(titles(&answer), ["Routing", "Handlers"]);
    Ok(())
}

/// The fastapi "Server Error": the vector ranking reads every vector of
/// the version from TOAST, and read each twice. A 768-dimension vector is two chunks there.
#[laravel::test]
async fn a_large_versions_ranking_reads_each_vector_once(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (version, document) = served("/acme/big", "Big", "latest", true).await?;
    let (version_id, document_id) = (version.id, document.id);
    // 60 % of the version matches the query's words.
    db::query!(
        "INSERT INTO snippets (library_version_id, document_id, generation, kind, title, description,
                               content, source_url, token_count, position, content_hash, embedding)
         SELECT {version_id}, {document_id}, 1, 'info', 'Section ' || i, '',
                CASE WHEN i % 5 < 3 THEN 'Declare a dependency.' ELSE 'Other prose.' END,
                'https://example.com/' || i, 5, i, i::text,
                array_fill(0.1::real, ARRAY[768])::vector
         FROM generate_series(1, 20000) AS i"
    )
    .statement()
    .await?;
    let before = chunks_read().await?;

    let answer = answer(&request("/acme/big", "declare a dependency")).await?;

    assert!(!answer.snippets.is_empty());
    assert_eq!(chunks_read().await? - before, 2 * 20_000);
    Ok(())
}

/// The TOAST chunks of `snippets` this session has read through the index.
async fn chunks_read() -> laravel::Result<i64> {
    db::query!("SELECT pg_stat_force_next_flush()").statement().await?;
    db::query!(
        "SELECT pg_stat_get_tuples_fetched(i.indexrelid) + pg_stat_get_xact_tuples_fetched(i.indexrelid) AS chunks
         FROM pg_class c JOIN pg_index i ON i.indrelid = c.reltoastrelid
         WHERE c.oid = 'snippets'::regclass"
    )
    .scalar()
    .await?
    .ok_or_else(|| laravel::Error::msg("snippets has no TOAST table"))
}

/// No snippet has a language, so asking for one changes the cache key and nothing else.
#[laravel::test]
async fn a_language_no_snippet_has_changes_nothing(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let (_, document) = served("/acme/demo", "Demo", "latest", true).await?;
    for (index, title) in ["Depends", "Depends with yield", "Sub-dependencies"]
        .into_iter()
        .enumerate()
    {
        snippet(
            &document,
            1,
            title,
            "Declare a dependency with Depends.",
            None,
            axis(index),
        )
        .await?;
    }
    let mut asked = request("/acme/demo", "Depends");
    let without = answer(&asked).await?;
    asked.language = Some("Python".to_owned());

    assert_eq!(answer(&asked).await?.snippets, without.snippets);
    Ok(())
}
