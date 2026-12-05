# WhatsApp for Laravel Rust

An expressive, type-safe, and Laravel-native integration for the WhatsApp Cloud API. Built for Rust, designed for Laravel.

Version 0.1 supports Laravel Rust 0.2 and Rust 1.99 or later. Set an explicit Meta Graph API version. The package validates the version format and passes it through to Meta. The messaging payloads and fixtures use the v27.0 contract. Meta's version guide identifies v27.0 as current, and its lifecycle table lists v21.0 through v26.0 as active as of December 2026. Check both when choosing and upgrading the version. Scoped user IDs depend on Meta's rollout and account capabilities. [Graph API versioning](https://developers.facebook.com/docs/graph-api/guides/versioning/) · [Version lifecycle](https://developers.facebook.com/docs/graph-api/changelog/versions) · [Scoped user IDs](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-scoped-user-ids)

## Install and register

Add the local checkout while the crate awaits publication.

```sh
cargo add --path ../whatsapp-for-laravel-rust
```

After publication, use `cargo add whatsapp-for-laravel-rust`. The Rust import is `whatsapp_for_laravel_rust`.

Register `WhatsAppServiceProvider` in your Laravel application builder.

```rust
use laravel::Application;
use whatsapp_for_laravel_rust::WhatsAppServiceProvider;

let app = Application::configure()
    .with_providers(|providers| {
        providers.add(WhatsAppServiceProvider);
    });
```

### Environment

| Variable | Value |
| --- | --- |
| `WHATSAPP_ACCESS_TOKEN` | Meta token with the `whatsapp_business_messaging` permission. Required for the default outbound client. |
| `WHATSAPP_PHONE_NUMBER_ID` | Meta business phone number ID. Required for the default outbound client. |
| `WHATSAPP_API_VERSION` | Explicit Graph version, for example `v27.0`. Required for the default outbound client. |
| `WHATSAPP_BUSINESS_ACCOUNT_ID` | Optional Meta business account ID. Sending and read receipts use the phone number ID. |
| `WHATSAPP_TIMEOUT` | Positive outbound request timeout in seconds. Defaults to `30`. |
| `WHATSAPP_WEBHOOK_ENABLED` | Registers webhook routes when `true`. Defaults to `false`. |
| `WHATSAPP_WEBHOOK_PATH` | Absolute static path for both webhook routes. Defaults to `/webhooks/whatsapp`. |
| `WHATSAPP_APP_SECRET` | Meta App Secret. Required when webhooks are enabled. |
| `WHATSAPP_VERIFY_TOKEN` | A random token you choose for subscription verification. Required when webhooks are enabled. |

Laravel reads the values into the `WhatsAppConfig` section. Override values with `config.section_mut::<WhatsAppConfig>()` in `with_config`. With webhook-only deployments, leave the token, phone number ID, and Graph version unset. Boot validates settings without contacting Meta. [Meta Cloud API setup](https://developers.facebook.com/documentation/business-messaging/whatsapp/get-started/)

## Send text, templates, and replies

Resolve `whatsapp().await?` inside a Laravel application scope, or declare `Inject<WhatsAppClient>` in your handler or listener. Recipient addresses can be international numbers with an optional leading plus or business-scoped user IDs as returned by Meta.

```rust
use whatsapp_for_laravel_rust::{Message, whatsapp};

async fn send_updates() -> laravel::Result<()> {
    let client = whatsapp().await?;

    let accepted = client.to("5492641234567")
        .send(Message::text("Your order is ready").preview_url(false))
        .await?;
    let message_id = accepted.messages[0].id.as_str();

    client.to("5492641234567")
        .send(Message::template("order_confirmed", "es_AR")
            .body(["John", "ORD-1024"]))
        .await?;

    // Supply the ID of the message being quoted.
    client.to("5492641234567").reply_to(message_id)
        .send(Message::text("Pickup starts at 9 AM"))
        .await?;
    Ok(())
}
```

`SendResponse` contains Meta message IDs, optional acceptance statuses, and resolved contacts. Use status webhooks to track delivery. Call `client.mark_as_read(&incoming_message_id).await?` with the ID of a received message.

Use `body_parameters` for named text, currency, or date-time values. Use `header` for a single text or existing media parameter. Use `button` with zero-based indexes for dynamic URL, quick reply, or coupon copy-code parameters.

```rust
use whatsapp_for_laravel_rust::{ButtonParameter, Message, TemplateParameter};

let template = Message::template("shipping_update", "en_US")
    .body_parameters([TemplateParameter::named_text("order_id", "ORD-1024")])
    .button(0, ButtonParameter::Url("ORD-1024".into()));
```

Meta validates the approved name and language, placeholder layout, button subtype and index, media eligibility, and account limits. The package checks local fields and supported shapes before sending. During the 24-hour customer service window you can send free-form text. Outside that window, use a pre-approved template. Observe consent and opt-out rules. Some authentication templates require a phone address even when a scoped user ID exists. [Service messages](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/send-messages) · [Template fundamentals](https://developers.facebook.com/documentation/business-messaging/whatsapp/templates/overview) · [Business Messaging Policy](https://business.whatsapp.com/policy)

### Use tenant credentials

Construct a client per credential set and reuse it for that account. Clone handles to reuse the underlying connection pool. The package uses Laravel's HTTP adapter in an active application scope. To allow standalone sends, construct the client outside Laravel. Provider clients and clients constructed in Laravel require an active application scope. Use `laravel::task::spawn` to preserve the scope in tasks. Standalone sends require a Tokio-compatible executor.

```rust
use whatsapp_for_laravel_rust::{ConnectionConfig, Error, WhatsAppClient};

fn tenant_client(token: String, phone_number_id: &str) -> Result<WhatsAppClient, Error> {
    WhatsAppClient::new(ConnectionConfig::new(token, phone_number_id, "v27.0"))
}
```

For local tests you can use `ConnectionConfig::base_url`. HTTPS is required for non-loopback hosts. Use only destinations you trust with the connection's bearer credential.

## Receive webhooks

1. Set `WHATSAPP_WEBHOOK_ENABLED=true`, the Meta App Secret, and your verification token.
2. Deploy the route behind a public HTTPS endpoint. Use the exact configured path.
3. Open your app's WhatsApp configuration in the Meta App Dashboard.
4. Enter the callback URL and the same verification token. Select **Verify and save**.
5. Subscribe to the `messages` field for `whatsapp_business_account`.
6. Subscribe your Meta app to the relevant WhatsApp Business Account. Use the dashboard test delivery to confirm receipt.

The GET route returns the challenge after it verifies the token. The POST route compares HMAC-SHA256 against the original request bytes before it decodes JSON and accepts bodies of up to 3,000,000 bytes. Forward the body and signature header unchanged. Exclude callback queries and bodies from proxy and application access logs. The query carries the verification token. [WhatsApp webhooks](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/overview) · [Meta webhook verification](https://developers.facebook.com/docs/graph-api/webhooks/getting-started/)

### Listen with Laravel events

Use `with_events` and `events.listen`, or use Laravel's `#[listener]` discovery in your application. The package emits `MessageReceived`, `MessageSent`, `MessageDelivered`, `MessageRead`, `MessageFailed`, `UnknownMessageReceived`, and `UnknownWebhookReceived`.

```rust
use laravel::container::Inject;
use laravel::event::Event;
use whatsapp_for_laravel_rust::{Message, WhatsAppClient};
use whatsapp_for_laravel_rust::events::MessageReceived;

async fn respond(
    event: Event<MessageReceived>,
    client: Inject<WhatsAppClient>,
) -> laravel::Result<()> {
    event.reply(&client)?.send(Message::text("Thanks for your message.")).await?;
    Ok(())
}

// In the application builder
let app = laravel::Application::configure().with_events(|events, _| {
    events.listen(respond);
});
```

`event.reply(&client)` checks the receiving business phone number before selecting the reply address. If several numbers receive webhooks, resolve the client using `event.metadata.phone_number_id`. Unknown events preserve raw JSON for explicit application handling. Treat it as customer data. [Laravel Rust events](https://laravel.com/rust/docs/events)

### Acknowledgement and duplicates

The provider waits for native event dispatch in entry and change order, with messages before statuses in each change. It returns 200 when all dispatches finish. A listener error stops processing and returns 500 without returning the listener's error details. Meta retries unsuccessful delivery for up to seven days. Earlier successful listeners can run again on replay. Separate deliveries can be duplicated or arrive out of order. Design listeners for safe replay, including any outbound side effects. [Meta webhook retries](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/overview)

For custom intake, disable the built-in routes and use `VerifiedWebhook::from_signed_body` with bounded raw bytes. Use `into_events` to persist or deduplicate events before acknowledging them. The package's default handler keeps no durable state.

### Run the chatbot example

Copy `.env.example` to `.env`. Set the Meta values, enable webhooks, and run the example.

```sh
cargo run --example chatbot
```

The example listens for incoming text and sends a contextual reply. Configure the callback as described above. Use a dedicated Meta test phone number and a test recipient. The example exposes `GET /up` for a local health check.

## Handle errors

Branch on `Error` or use `is_authentication_failure`, `is_authorization_failure`, and `is_rate_limited`. For a response error, `meta_error()` exposes the HTTP status, Graph code and subcode, details, trace identifier, and `Retry-After` header when present. Default formatting omits remote free-form text. Treat fields that you access explicitly as sensitive data.

`is_outcome_unknown()` flags network failures, timeouts, inconclusive success bodies, and server errors. The transport disables retries and redirects. A rate limit or timeout provides no guarantee that repeating a send is safe.

## Test without Meta

Enable the `testing` feature and install the fake in a fresh Laravel application for each test. The fake uses the real serialization path and Laravel's native HTTP recording.

```rust
use whatsapp_for_laravel_rust::{Message, testing, whatsapp};

async fn exercise_test_scope() -> laravel::Result<()> {
    let fake = testing::fake();
    fake.assert_nothing_sent();
    whatsapp().await?.to("5492641234567")
        .send(Message::template("order_confirmed", "es_AR"))
        .await?;
    fake.assert_sent_to("5492641234567", |message| message.is_template("order_confirmed"));
    fake.assert_sent_template("order_confirmed");
    fake.assert_sent_count(1);
    Ok(())
}
```

Use Laravel's `http::client::fake()` directly to stub failures, custom endpoints, or arbitrary responses. Package tests use fresh application scopes and loopback servers. [Laravel Rust HTTP fakes](https://laravel.com/rust/docs/http-client#testing)

## Cargo features and limits

| Feature | Behavior |
| --- | --- |
| `webhooks` | Enabled by default. Adds verification, decoding, routes, and native events. |
| `testing` | Adds application-scoped WhatsApp fakes and message assertions. |

Use `--no-default-features` for outbound messaging alone. Version 0.1 has one default connection and supports explicit clients for other phones and portfolios. Template media headers can use existing media. Group messages and unsupported inbound formats surface as unknown events. See the [roadmap](docs/roadmap.md) for rich messaging, named connections, and durable processing.

## Contribute

Use English for code and documentation. Run the [validation commands](AGENTS.md) before proposing changes. Review the [architecture](docs/architecture.md) when editing provider registration, transport behavior, or webhook delivery. The project uses the [MIT license](LICENSE). Release notes are in the [changelog](CHANGELOG.md).
