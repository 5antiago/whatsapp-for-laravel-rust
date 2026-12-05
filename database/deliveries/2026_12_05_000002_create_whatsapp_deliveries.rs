use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("whatsapp_deliveries", |table| {
            table.id();
            table.string("application_scope");
            table.string("connection_name");
            table.string("phone_number_id");
            table.string("provider_message_id").length(256);
            table.string("correlation_id").length(512).nullable();
            table.big_integer("accepted_at").nullable();
            table.big_integer("sent_at").nullable();
            table.big_integer("delivered_at").nullable();
            table.big_integer("read_at").nullable();
            table.big_integer("failed_at").nullable();
            table.big_integer("unknown_at").nullable();
            table.big_integer("last_observed_at");
            table
                .unique([
                    "application_scope",
                    "connection_name",
                    "phone_number_id",
                    "provider_message_id",
                ])
                .name("wa_deliveries_identity_unique");
            table
                .index(["application_scope", "last_observed_at", "id"])
                .name("wa_deliveries_retention");
        })
        .await?;

    tx.schema()
        .create("whatsapp_delivery_observations", |table| {
            table.id();
            table
                .foreign_id("delivery_id")
                .references("whatsapp_deliveries")
                .cascade_on_delete();
            table.string("observation_key");
            table.string("status");
            table.big_integer("occurred_at");
            table.big_integer("observed_at");
            table.big_integer("error_code").nullable();
            table
                .unique(["delivery_id", "observation_key"])
                .name("wa_delivery_observations_unique");
            table
                .index(["delivery_id", "id"])
                .name("wa_delivery_observations_history");
        })
        .await
}
