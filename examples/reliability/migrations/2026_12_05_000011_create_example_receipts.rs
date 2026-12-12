use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE whatsapp_example_receipts (event_key VARCHAR(67) PRIMARY KEY)",
    )
    .statement()
    .await?;
    Ok(())
}
