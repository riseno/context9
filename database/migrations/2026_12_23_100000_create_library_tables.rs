use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema().ensure_vector_extension().await?;
    tx.query("CREATE EXTENSION IF NOT EXISTS pg_trgm").statement().await?;

    tx.schema()
        .create("libraries", |table| {
            table.id();
            table.string("slug").unique();
            table.string("kind").default("git");
            table.string("title");
            table.text("description");
            table.string("repo_url");
            table.string("default_branch").nullable();
            table.string("license").nullable();
            table.big_integer("stars").nullable();
            table.double("trust_score").nullable();
            table.string("state").default("queued");
            table.json("config").nullable();
            table.json("rules").nullable();
            table.timestamp("last_indexed_at").nullable();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("library_versions", |table| {
            table.id();
            table.foreign_id("library_id").constrained().cascade_on_delete();
            table.string("label");
            table.string("git_ref").nullable();
            table.string("commit_sha").nullable();
            table.boolean("is_default").default(false);
            table.string("state").default("queued");
            table.text("error").nullable();
            table.integer("generation").default(0);
            table.big_integer("total_snippets").default(0);
            table.big_integer("total_tokens").default(0);
            table.timestamp("indexed_at").nullable();
            table.timestamps();

            table.unique(["library_id", "label"]);
        })
        .await?;

    tx.schema()
        .create("documents", |table| {
            table.id();
            table.foreign_id("library_version_id").constrained().cascade_on_delete();
            table.integer("generation");
            table.string("path").length(1024);
            table.string("kind");
            table.string("content_hash");
            table.big_integer("bytes");
            table.text("title").nullable();

            table.index(["library_version_id", "generation"]);
        })
        .await?;

    tx.schema()
        .create("snippets", |table| {
            table.id();
            table.foreign_id("library_version_id").constrained().cascade_on_delete();
            table.foreign_id("document_id").constrained().cascade_on_delete();
            table.integer("generation");
            table.string("kind");
            table.text("title");
            table.text("description");
            table.string("language").nullable();
            table.text("code").nullable();
            table.text("content");
            table.text("source_url");
            table.integer("token_count");
            table.integer("position");
            table.string("content_hash");
            table.vector("embedding", 768).nullable();

            table.index(["library_version_id", "generation"]);
        })
        .await?;

    tx.query(
        "ALTER TABLE snippets ADD COLUMN tsv tsvector GENERATED ALWAYS AS \
         (to_tsvector('english', title || ' ' || description || ' ' || content)) STORED",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX snippets_tsv_index ON snippets USING gin (tsv)").statement().await?;
    tx.query("CREATE INDEX libraries_title_trgm_index ON libraries USING gin (lower(title) gin_trgm_ops)")
        .statement()
        .await?;
    tx.query("CREATE INDEX libraries_slug_trgm_index ON libraries USING gin (slug gin_trgm_ops)")
        .statement()
        .await?;

    tx.schema()
        .create("index_runs", |table| {
            table.id();
            table.foreign_id("library_version_id").constrained().cascade_on_delete();
            table.string("workflow_run_id").nullable();
            table.string("stage");
            table.json("stats").nullable();
            table.text("error").nullable();
            table.timestamp("started_at");
            table.timestamp("finished_at").nullable();
        })
        .await
}
