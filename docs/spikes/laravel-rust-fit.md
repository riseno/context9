# Laravel Rust 0.4 fit spike (T02)

Probed with `#[laravel::test]` tests against `pgvector/pgvector:pg17` (Postgres 17.12) and `laravel-rust` 0.4.0. Every probe below passed; the throwaway test file and migration were deleted afterwards.

Fixed decisions (not re-opened): `vector(768)`; retrieval is hand-written SQL with reciprocal rank fusion, not the framework `search` feature; embedding runs sequentially inside one workflow step.

| Probe | Outcome |
| --- | --- |
| (a) vector column | Works. `tx.schema().ensure_vector_extension().await?` then `table.vector("embedding", 768).nullable()`. Insert with `values! { embedding: db::vector(&v) }`; read back with `.value::<Vector>("embedding")` (`db::Vector` derefs to `[f32]`). |
| (b) RRF CTE via `db::query!` | Works. Bind the query embedding as a `db::Vector` value (`let qv = Vector::from(embedding)`), not `db::vector(..)` (that returns a builder `Expr`). PostgreSQL infers the type from `embedding <=> {qv}`; the same capture may appear twice. Rows come back with `.select()` and `row.try_get("col")`. |
| (c) `db::search` + `relevance()` | Works. `let s = db::search(["title"], terms).websearch(); db::table(t).select(("title", s.relevance().alias("score"))).filter(s.clone()).order_by(s)`. It needs `table.full_text([...])` on exactly those columns and searches columns, not a stored `tsvector`, so retrieval uses raw SQL over our generated `tsv` instead. |
| (d) `pg_trgm` + `similarity` | Works. `tx.query("CREATE EXTENSION IF NOT EXISTS pg_trgm").statement().await?` in a migration; `db::query!("SELECT similarity(a, b)::float8").scalar::<f64>()`. Trigram GIN index: `CREATE INDEX … USING gin (title gin_trgm_ops)`. |
| (e) generated `tsvector` + GIN | Works; `EXPLAIN` shows a bitmap scan on the GIN index. The schema builder has no `tsvector` type, so add the column with raw SQL after `create`. |
| (f) two-step workflow in tests | Works. A `#[derive(Queueable)]` struct with `#[workflow(name = "…")] impl { async fn handle(self, run: &Run) }`; `app.workflow(W { .. }).await` then `run.assert_completed()`. Steps that write rows see the test's transaction (memory workflow store, sync queue). |
| (g) `Throttle::per_minute(2)` | Works: the third request is `429` with `retry-after`. `route.get(..).middleware(Throttle::per_minute(n).bucket("name"))`; extra test routes via `app::testing::configure().with_routing(..)`. |
| (h) `halfvec` | Gap confirmed: no `halfvec` in the 0.4.0 schema builder, query builder or docs (`grep -ri halfvec` finds nothing). Workaround: `vector(768)` now; raw SQL if T29 needs `halfvec`. |

Gaps from PLAN §0.2, confirmed or corrected:

- RRF fusion helper: not in the framework; the CTE in (b) is enough (no helper needed).
- `search` feature: confirmed unfit for us. It hard-codes the column name `embedding` (`EMBEDDING_COLUMN`), searches model columns rather than a version-scoped, generation-scoped snippet set, and only offers one app-wide `embed_with` hook.
- Embedding provider: confirmed absent in 0.4 (0.5.0, released 2026-12-22, adds an `ai` feature with embeddings; out of scope while we are pinned to 0.4).
- Service-provider trait (for T07): `laravel::foundation::ServiceProvider`, registered with `.with_providers(|providers| { providers.add(X); })` (packages.md). There is no `laravel::package` module.
- `/api` prefix (for T10): `routing.api(routes::api::routes)` mounts at `/api` (`laravel route:list` shows `/api/version`).

## Migration snippet for Task 4 ((d) and (e))

```rust
use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema().ensure_vector_extension().await?;
    tx.query("CREATE EXTENSION IF NOT EXISTS pg_trgm").statement().await?;

    tx.schema()
        .create("spike_items", |table| {
            table.id();
            table.string("title");
            table.text("body");
            table.vector("embedding", 768).nullable();
        })
        .await?;

    tx.query(
        "ALTER TABLE spike_items ADD COLUMN tsv tsvector \
         GENERATED ALWAYS AS (to_tsvector('english', title || ' ' || body)) STORED",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX spike_items_tsv_index ON spike_items USING gin (tsv)").statement().await?;
    tx.query("CREATE INDEX spike_items_title_trgm ON spike_items USING gin (title gin_trgm_ops)")
        .statement()
        .await?;

    Ok(())
}
```

## RRF query for Task 9 ((b))

```rust
let qv = Vector::from(embedding);
let rows = db::query!(
    "WITH vec AS (
        SELECT id, row_number() OVER (ORDER BY embedding <=> {qv}) AS r
        FROM spike_items ORDER BY embedding <=> {qv} LIMIT 50
    ), fts AS (
        SELECT id, row_number() OVER (ORDER BY ts_rank_cd(tsv, websearch_to_tsquery('english', {q})) DESC) AS r
        FROM spike_items WHERE tsv @@ websearch_to_tsquery('english', {q}) LIMIT 50
    )
    SELECT s.title, COALESCE(1.0 / (60 + vec.r), 0) + COALESCE(1.0 / (60 + fts.r), 0) AS score
    FROM spike_items s LEFT JOIN vec ON vec.id = s.id LEFT JOIN fts ON fts.id = s.id
    WHERE vec.id IS NOT NULL OR fts.id IS NOT NULL
    ORDER BY score DESC, s.id"
)
.select()
.await?;
```
