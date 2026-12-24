use laravel::db::Transaction;

/// `add_trust_inputs` marked every library it found `operator`, the on-demand ones too, which then
/// scored as an operator's. Nothing recorded how those were found; most are registry picks, and
/// `registry` is the closest the trust score has.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query("UPDATE libraries SET found_via = 'registry' WHERE origin = 'on_demand' AND found_via = 'operator'")
        .statement()
        .await?;
    Ok(())
}
