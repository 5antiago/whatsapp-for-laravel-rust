use std::process::ExitCode;

use laravel::Application;
use laravel::console::{Console, command};
use laravel::db;
use laravel::event::{Event, listener};
use whatsapp_for_laravel_rust::events::MessageReceived;
use whatsapp_for_laravel_rust::notifications::WhatsAppNotification;
use whatsapp_for_laravel_rust::{
    ConnectionConfig, Message, SendQueueOptions, WhatsAppConnectionsConfig, WhatsAppId,
    WhatsAppServiceProvider, whatsapp_connections,
};

laravel::db::migrations!(fn migrations = "examples/reliability/migrations");

#[listener]
async fn record_incoming(event: Event<MessageReceived>) -> laravel::Result<()> {
    let key = event.idempotency_key();
    db::query!(
        "INSERT INTO whatsapp_example_receipts (event_key) VALUES ({key})
         ON CONFLICT (event_key) DO NOTHING"
    )
    .insert()
    .await?;
    Ok(())
}

/// Queue an approved order template from the orders connection.
#[command("example:notify")]
async fn notify(console: &mut Console, recipient: String) -> laravel::Result<()> {
    let phone = whatsapp_connections().await?.connection("orders")?;
    let message = WhatsAppNotification::new(
        &phone,
        Message::template("order_ready", "en_US").body(["ORD-42"]),
    )?;
    let job_id = message
        .queue_to(WhatsAppId::new(recipient)?, SendQueueOptions::default())
        .await?;
    console.line(format!("Queued Laravel job {job_id}."));
    Ok(())
}

fn main() -> ExitCode {
    Application::configure()
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_migrations(migrations())
        .with_config(|config, env| {
            let mut connections = WhatsAppConnectionsConfig::new();
            for (name, token, phone, account) in [
                (
                    "support",
                    "WHATSAPP_ACCESS_TOKEN",
                    "WHATSAPP_PHONE_NUMBER_ID",
                    "WHATSAPP_BUSINESS_ACCOUNT_ID",
                ),
                (
                    "orders",
                    "EXAMPLE_ORDERS_TOKEN",
                    "EXAMPLE_ORDERS_PHONE_ID",
                    "EXAMPLE_ORDERS_ACCOUNT_ID",
                ),
            ] {
                if let (Some(token), Some(phone), Some(version)) = (
                    env.get::<String>(token),
                    env.get::<String>(phone),
                    env.get::<String>("WHATSAPP_API_VERSION"),
                ) && !token.is_empty()
                    && !phone.is_empty()
                {
                    let mut connection = ConnectionConfig::new(token, phone, version);
                    if let Some(account) =
                        env.get::<String>(account).filter(|value| !value.is_empty())
                    {
                        connection = connection.business_account_id(account);
                    }
                    connections = connections.with_connection(name, connection);
                }
            }
            if env
                .get::<String>("WHATSAPP_ACCESS_TOKEN")
                .is_some_and(|token| !token.is_empty())
            {
                config.set(connections.with_default("support"));
            }
        })
        .with_events(|events, _| {
            events.discover(env!("CARGO_CRATE_NAME"));
        })
        .with_commands(|commands, _| {
            commands.discover(env!("CARGO_CRATE_NAME"));
        })
        .run()
}
