use laravel::db::{AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !matches!(tx.driver(), Driver::Postgres | Driver::Sqlite) {
        return Err(laravel::abort_with(
            500,
            "WhatsApp inbox migrations require PostgreSQL or SQLite",
        ));
    }

    tx.schema()
        .create("whatsapp_inbox", |table| {
            table.id();
            table.string("scope");
            table.string("dedup_key");
            table.text("connection").nullable();
            table.text("payload").nullable();
            table.string("state").default("pending");
            table.big_integer("generation").default(0);
            table.big_integer("attempts").default(0);
            table.big_integer("created_at");
            table.big_integer("ready_at");
            table.big_integer("dispatch_at");
            table.big_integer("terminal_at").nullable();
            table.string("error_code").nullable();
            table.unique(["scope", "dedup_key"]);
        })
        .await?;

    for sql in [
        "CREATE INDEX whatsapp_inbox_dispatch ON whatsapp_inbox (scope, dispatch_at, id)
         WHERE state IN ('pending', 'retry', 'processing')",
        "CREATE INDEX whatsapp_inbox_ready ON whatsapp_inbox (scope, ready_at, id)
         WHERE state IN ('pending', 'retry', 'processing')",
        "CREATE INDEX whatsapp_inbox_terminal ON whatsapp_inbox (scope, terminal_at, id)
         WHERE terminal_at IS NOT NULL",
        "CREATE INDEX whatsapp_inbox_failed ON whatsapp_inbox (scope, id)
         WHERE state = 'failed'",
    ] {
        tx.query(sql).statement().await?;
    }

    Ok(())
}
