use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("libraries", |table| {
            table.string("redirect_to").nullable();
        })
        .await
}
