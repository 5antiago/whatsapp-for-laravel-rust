//! Run with cargo run --example business --all-features. All Graph requests are fake.
#[cfg(feature = "flow-endpoint")]
mod exchange;
use laravel::{
    Application,
    event::{Event, listener},
};
use serde::Deserialize;
use whatsapp_for_laravel_rust::{
    ConnectionConfig, Message, ProductRetailerId, ProductSection, WhatsAppClient,
    events::{MessageReceived, TemplateStatusUpdated},
    management::{FlowCategory, FlowDefinition, TemplateCategory, TemplateDefinition},
    testing::{business_fixtures, fake_with},
};

const CUSTOMER: &str = "16505551234";

async fn templates(client: &WhatsAppClient) -> laravel::Result<()> {
    let templates = client.templates();
    let definition = TemplateDefinition::new(
        "order_ready",
        "en_US",
        TemplateCategory::Utility,
        "Hello {{1}}, your order is ready.",
    )
    .examples(["Ada"]);
    let submitted = templates.create(definition).await?;
    let variants = templates
        .list()?
        .name("order_ready")
        .limit(10)
        .fetch()
        .await?;
    if variants.data.iter().any(|item| item.id == submitted.id) {
        let current = templates.get(&submitted.id).await?;
        if current.status.as_deref() == Some("APPROVED") {
            client
                .to(CUSTOMER)
                .send(Message::template("order_ready", "en_US").body(["Ada"]))
                .await?;
        }
    }
    Ok(())
}

#[listener]
async fn approval(event: Event<TemplateStatusUpdated>) {
    if event.status == "APPROVED" {
        println!("A template is ready for use.");
    }
}

async fn products(client: &WhatsAppClient) -> laravel::Result<()> {
    let settings = client.commerce().settings().await?;
    if settings.is_catalog_visible.is_none() {
        println!("Meta did not report catalog visibility.");
    }
    let catalogs = client.commerce().catalogs()?.fetch().await?;
    if let Some(catalog) = catalogs.data.first() {
        let item = ProductRetailerId::new("SKU-1")?;
        client
            .to(CUSTOMER)
            .send(Message::product(catalog.id.clone(), item.clone()).body("In stock"))
            .await?;
        client
            .to(CUSTOMER)
            .send(
                Message::products(catalog.id.clone())
                    .header("Available now")
                    .body("Select an item")
                    .section(
                        ProductSection::new("Teas")
                            .product(item)
                            .product(ProductRetailerId::new("SKU-2")?),
                    ),
            )
            .await?;
    }
    Ok(())
}

async fn feedback(client: &WhatsAppClient) -> laravel::Result<()> {
    let flows = client.flows();
    let definition = FlowDefinition::from_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/business/feedback.json"
    ))
    .await?;
    let draft = flows.create("feedback", FlowCategory::Survey).await?;
    let validation = flows.upload_json(&draft, definition).await?;
    if validation.success && validation.validation_errors.is_empty() {
        client
            .to(CUSTOMER)
            .send(
                Message::flow(draft)
                    .draft()
                    .body("Tell us about your visit")
                    .cta("Give feedback")
                    .token("offline-test-only")
                    .navigate("FEEDBACK"),
            )
            .await?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct Feedback {
    comments: String,
}

#[listener]
async fn receive(event: Event<MessageReceived>) -> laravel::Result<()> {
    if let Some(order) = event.message.order()
        && order.catalog_id.as_str() == "90003"
    {
        for item in &order.product_items {
            if matches!(item.product_retailer_id.as_str(), "SKU-1" | "SKU-2")
                && (1..=5).contains(&item.quantity)
            {
                check_stock(&item.product_retailer_id, item.quantity);
            }
        }
    }
    if let Some(reply) = event.message.flow_response()
        && reply.token() == Some("offline-test-only")
    {
        let data: Feedback = reply.deserialize()?;
        if !data.comments.trim().is_empty() {
            println!("Feedback received.");
        }
    }
    Ok(())
}

fn check_stock(sku: &ProductRetailerId, quantity: u64) -> bool {
    let stock = match sku.as_str() {
        "SKU-1" => 2,
        "SKU-2" => 4,
        _ => 0,
    };
    quantity <= stock
}

fn main() -> laravel::Result<()> {
    #[cfg(feature = "flow-endpoint")]
    let _provider = exchange::FeedbackProvider;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let app = Application::configure()
            .with_events(|events, _| {
                events.discover(env!("CARGO_CRATE_NAME"));
            })
            .create();
        app.scope(async || -> laravel::Result<()> {
            let client = WhatsAppClient::new(
                ConnectionConfig::new("offline", "111", "v27.0").business_account_id("222"),
            )?;
            let fake = fake_with(|http| {
                business_fixtures(
                    http,
                    client.phone_number_id(),
                    client.business_account_id().unwrap(),
                )
            });
            templates(&client).await?;
            products(&client).await?;
            feedback(&client).await?;
            fake.assert_sent_count(4);
            println!("Verified four offline sends.");
            Ok(())
        })
        .await
    })
}
