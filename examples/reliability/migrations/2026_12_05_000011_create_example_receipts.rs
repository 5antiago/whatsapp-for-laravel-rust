use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE whatsapp_example_receipts (event_key VARCHAR(67) PRIMARY KEY)",
    )
    .statement()
    .await?;
    Ok(())
}
