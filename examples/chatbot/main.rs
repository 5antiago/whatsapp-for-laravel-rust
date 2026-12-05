use std::process::ExitCode;

use laravel::Application;
use laravel::container::Inject;
use laravel::event::{Event, listener};
use whatsapp_for_laravel_rust::events::MessageReceived;
use whatsapp_for_laravel_rust::{Message, WhatsAppClient, WhatsAppServiceProvider};

#[listener]
async fn respond(
    event: Event<MessageReceived>,
    client: Inject<WhatsAppClient>,
) -> laravel::Result<()> {
    let reply = match event.message.text().trim() {
        "hello" => "Welcome!",
        "help" => "How can we help you?",
        _ => "Thanks for your message.",
    };
    event.reply(&client)?.send(Message::text(reply)).await?;
    Ok(())
}

fn main() -> ExitCode {
    Application::configure()
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.health("/up");
        })
        .with_events(|events, _| {
            events.discover(env!("CARGO_CRATE_NAME"));
        })
        .run()
}
