use std::process::ExitCode;

use laravel::Application;
use laravel::container::Inject;
use laravel::event::{Event, listener};
use whatsapp_for_laravel_rust::events::{IncomingContent, InteractiveReply, MessageReceived};
use whatsapp_for_laravel_rust::{Error, Message, WhatsAppConnections, WhatsAppServiceProvider};

#[listener]
async fn respond(
    event: Event<MessageReceived>,
    connections: Inject<WhatsAppConnections>,
) -> laravel::Result<()> {
    let client = event.connection(&connections)?;
    let reply = event.reply(&client)?;
    if event.message.order().is_some() || event.message.flow_response().is_some() {
        return Ok(());
    }
    match event.message.content() {
        IncomingContent::InteractiveReply(InteractiveReply::Button(button)) => {
            // The menu's actions are public. Authorize the sender before adding private actions.
            match button.id.as_str() {
                "hours" => {
                    let document = client
                        .media()
                        .upload_bytes(
                            "Support hours\nMonday to Friday, 9 AM to 5 PM\n",
                            "support-hours.txt",
                            "text/plain",
                        )
                        .await?;
                    reply
                        .send(Message::document(document.id).filename("support-hours.txt"))
                        .await?;
                }
                "delivery" => {
                    reply
                        .send(Message::request_location("Share your delivery location."))
                        .await?;
                }
                _ => {}
            }
        }
        IncomingContent::Audio(audio) => {
            let received = client
                .media()
                .with_download_limit(16 * 1024 * 1024)
                .download(&audio.media.id)
                .await?;
            reply
                .send(Message::text(format!(
                    "I received your audio ({} bytes).",
                    received.bytes.len()
                )))
                .await?;
        }
        IncomingContent::Location(_) => {
            let sender = event.message.sender().ok_or(Error::InvalidMessage(
                "the incoming message has no reply address",
            ))?;
            client
                .to(sender)
                .send(Message::reaction(event.message.id.clone(), "👍"))
                .await?;
        }
        IncomingContent::Text(_) => {
            reply
                .send(
                    Message::buttons("What can I help you with?")
                        .header("Customer support")
                        .button("hours", "Support hours")
                        .button("delivery", "Delivery location"),
                )
                .await?;
        }
        _ => {}
    }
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
