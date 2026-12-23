use laravel::db::Transaction;

/// Gives git libraries off GitHub the slug `/{host}/{owner}~{name}`, and moves redirects to them
/// along. A library added with a clone URL of its own (`--url`) has a slug that doesn't match its
/// URL, and keeps it.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query(
        r"CREATE TEMPORARY TABLE reslugged AS
          SELECT id, slug AS old_slug, lower('/' || m[1] || '/' || m[2] || '~' || m[3]) AS new_slug
          FROM libraries, regexp_match(repo_url, '^https://(?:www\.)?([^/]+)/([^/]+)/([^/]+)$') AS m
          WHERE kind = 'git' AND lower(m[1]) <> 'github.com' AND slug = lower('/' || m[2] || '/' || m[3])",
    )
    .statement()
    .await?;
    tx.query(
        "UPDATE libraries SET redirect_to = reslugged.new_slug FROM reslugged \
         WHERE libraries.redirect_to = reslugged.old_slug",
    )
    .statement()
    .await?;
    tx.query("UPDATE libraries SET slug = reslugged.new_slug FROM reslugged WHERE libraries.id = reslugged.id")
        .statement()
        .await?;
    tx.query("DROP TABLE reslugged").statement().await?;
    Ok(())
}
