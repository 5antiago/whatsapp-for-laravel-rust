# WhatsApp for Laravel Rust

An expressive, type-safe, and Laravel-native integration for the WhatsApp Cloud API. Built for Rust, designed for Laravel.

Version 0.6 supports Laravel Rust 0.4 and Rust 1.99 or later. Set an explicit Meta Graph API version. The package validates the version format and passes it through to Meta. The messaging payloads and fixtures use the v27.0 contract. Check the version lifecycle and account capabilities when picking your version. [Graph API versioning](https://developers.facebook.com/docs/graph-api/guides/versioning/) · [Version lifecycle](https://developers.facebook.com/docs/graph-api/changelog/versions) · [Scoped user IDs](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-scoped-user-ids)

## Install and register

```sh
cargo add whatsapp-for-laravel-rust@0.6.0
```

The Rust import is `whatsapp_for_laravel_rust`. The default profile uses inline webhooks and needs no queue or database. The [reliability guide](docs/reliability.md) covers asynchronous and durable deployments, and the [example app](examples/reliability/README.md) runs them locally.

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

### Configure multiple business numbers

Set `WhatsAppConnectionsConfig` in the application builder. Store each token in your application's secret store or environment. Each connection can set its own Graph version, timeout, and optional business account ID.

```rust
use laravel::Application;
use whatsapp_for_laravel_rust::{
    ConnectionConfig, Message, WhatsAppConnectionsConfig, WhatsAppServiceProvider, whatsapp,
};

let app = Application::configure()
    .with_providers(|providers| {
        providers.add(WhatsAppServiceProvider);
    })
    .with_config(|config, env| {
        let sales: String = env.get("SALES_WHATSAPP_TOKEN").expect("configure sales token");
        let support: String = env.get("SUPPORT_WHATSAPP_TOKEN").expect("configure support token");
        config.set(
            WhatsAppConnectionsConfig::new()
                .with_connection("sales", ConnectionConfig::new(sales, "100001", "v27.0"))
                .with_connection(
                    "support",
                    ConnectionConfig::new(support, "100002", "v27.0").business_account_id("200001"),
                )
                .with_default("sales"),
        );
    });

async fn send_support_update(customer: &str) -> laravel::Result<()> {
    let support = whatsapp().await?.connection("support")?;
    support.to(customer).send(Message::text("How can we help?")).await?;
    Ok(())
}
```

Replace the example phone and business account IDs with your Meta IDs. Named settings supply outbound configuration when present. Otherwise, the legacy environment variables configure the connection named `default`. With named settings, select a default explicitly or name one connection `default`. Boot rejects duplicate names, duplicate phone number IDs, and missing defaults. Look up clients by name or phone number with `whatsapp_connections().await?` or `Inject<WhatsAppConnections>`.

The built-in webhook routes accept multiple phone numbers under one Meta app and one signing secret. For separate Meta apps, supply dedicated routes and specify each route's secret in trusted application configuration before verifying the raw payload. See [custom intake](#acknowledgement-and-duplicates).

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

Meta validates the approved name and language, placeholder layout, button subtype and index, media eligibility, and account limits. The package checks local fields and supported shapes before sending. Use free-form and interactive service messages during the 24-hour customer service window after the user's last message. Outside that window, use a pre-approved template. Observe consent and opt-out rules. Some authentication templates require a phone address even when a scoped user ID exists. [Service messages](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/send-messages) · [Template fundamentals](https://developers.facebook.com/documentation/business-messaging/whatsapp/templates/overview) · [Business Messaging Policy](https://business.whatsapp.com/policy)

## Send rich messages

Use a typed media ID or a public URL Meta can fetch. Image, video, and document builders accept captions. Documents also accept a filename. Audio supports `.voice(true)` on Graph versions with voice message support. Use mono Ogg Opus for voice. Sticker messages accept static or animated WebP.

```rust,no_run
use whatsapp_for_laravel_rust::{Contact, Message, WhatsAppClient};

async fn send_details(client: &WhatsAppClient, customer: &str) -> laravel::Result<()> {
    client.to(customer)
        .send(Message::image_url("https://example.com/product.jpg").caption("Your order is ready"))
        .await?;
    client.to(customer)
        .send(Message::location(-31.5375, -68.5364).name("Main office").address("San Juan, Argentina"))
        .await?;
    let contact = Contact::new("Customer Support")
        .phone("+5492641234567")
        .email("support@example.com");
    client.to(customer).send(Message::contacts([contact])).await?;
    Ok(())
}
```

For [contact messages](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/contacts-messages.md), the example sends “Customer Support” as both `formatted_name` and `first_name`. The package keeps the full name intact. Setting any first, middle or last name, prefix or suffix disables this fallback. Blank display names and blank explicit components fail local validation. Queue jobs and notifications store the prepared payload, so the fix applies to newly prepared messages.

Use a typed `MessageId` for a reaction. Meta can reject deleted messages, other reactions, messages from a different chat, and messages older than 30 days. Removal uses an explicit operation. [Meta reaction messages](https://www.postman.com/meta/whatsapp-business-platform/request/st3lkd6/send-reply-with-reaction-message)

```rust,no_run
use whatsapp_for_laravel_rust::{Message, MessageId, WhatsAppClient};

async fn update_reaction(
    client: &WhatsAppClient,
    customer: &str,
    target: MessageId,
    remove: bool,
) -> laravel::Result<()> {
    let reaction = if remove {
        Message::remove_reaction(target)
    } else {
        Message::reaction(target, "👍")
    };
    client.to(customer).send(reaction).await?;
    Ok(())
}
```

### Send buttons, lists, and location requests

Reply buttons support one to three choices and an optional text, image, video, or document header. Lists support up to ten rows across all sections and an optional text header. Both accept a footer. Button and row IDs must be unique within their message. [Reply buttons](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/interactive-reply-buttons-messages/) · [List messages](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/interactive-list-messages/)

```rust,no_run
use whatsapp_for_laravel_rust::{ListSection, Message, WhatsAppClient};

async fn send_menu(client: &WhatsAppClient, customer: &str) -> laravel::Result<()> {
    let buttons = Message::buttons("What would you like to do?")
        .header("Customer support")
        .button("orders", "My orders")
        .button("support", "Get support");
    client.to(customer).send(buttons).await?;

    let list = Message::list("Which category?", "View categories")
        .section(ListSection::new("Electronics")
            .row("phones", "Phones", "Browse smartphones")
            .row_without_description("computers", "Computers"));
    client.to(customer).send(list).await?;

    client.to(customer)
        .send(Message::request_location("Please share your delivery location."))
        .await?;
    Ok(())
}
```

## Upload and download media

```rust,no_run
use whatsapp_for_laravel_rust::{Message, WhatsAppClient};

async fn send_invoice(client: &WhatsAppClient, customer: &str) -> laravel::Result<()> {
    let upload = client.media().upload_file("invoice.pdf").await?;
    client.to(customer)
        .send(Message::document(upload.id).filename("invoice.pdf").caption("Your invoice"))
        .await?;
    Ok(())
}
```

Use `upload_bytes(bytes, filename, mime)` for data already in memory. Files stream asynchronously from a regular local file. Keep the source file stable until the request finishes. Relative paths use the process working directory. Laravel Rust 0.2 accepts file paths and in-memory attachments for multipart requests. Arbitrary readers have no native multipart adapter, and the application HTTP fake snapshots attached files in memory.

| Media | Formats | Upload limit |
| --- | --- | --- |
| Image | JPEG, PNG, static WebP | 5 MiB |
| Audio | AAC, AMR, MP3, M4A, mono Ogg Opus | 16 MiB |
| Video | MP4 and 3GPP with H.264 video and up to one AAC audio stream | 16 MiB |
| Document | Plain text, PDF, and Microsoft Word, Excel, and PowerPoint formats | 100 MiB |
| Sticker | Static and animated WebP | 100 KiB static, 500 KiB animated |

Use `upload_sticker_file` or `upload_sticker_bytes` to apply the sticker limits. For Ogg Opus bytes, pass `audio/ogg; codecs=opus`. The package checks MIME, byte limits, and the WebP container header for sticker size classification. Meta validates codecs, image dimensions, and media contents. [Meta supported media types](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media#supported-media-types)

`retrieve(&id)` returns metadata and a URL that expires after five minutes. Prefer `download(&id)` for bytes in memory or `download_to(&id, path)` to stream to a new file. Both resolve a fresh URL, authenticate the content request, and refresh the URL once after a content HTTP 404. They check available length and SHA-256 metadata and enforce the byte limit throughout the transfer. Use `.with_download_limit(bytes)` to change the default 100 MiB limit.

The production content destination is the HTTPS WhatsApp attachments endpoint at `lookaside.fbsbx.com`. Redirects are rejected. An explicit HTTP loopback Graph endpoint can serve content from its own origin for local tests. Keep temporary URLs and downloaded bytes out of logs. Choose destination filenames yourself in a directory the application controls. File downloads publish the verified file without replacing existing files. Treat media contents as untrusted. [Meta media API](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media)

Metadata retrieval and `delete(&id)` include the client's phone number ID, so Meta checks ownership. Media IDs from uploads, metadata, and verified webhooks retain their owning phone in memory. The client rejects a known mismatch when sending or managing media. When persisting a media ID, store its owner separately and select that connection before reusing the ID string. Deleting a media resource leaves previously sent messages in recipients' chats. Meta documents a 30-day retention period for uploads and seven days of availability for media IDs from webhooks. [Media ID availability](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media#get-media-id)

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

`MessageReceived` covers text, media references, locations, contact cards, reactions, interactive selections, and template quick replies. Incoming media references require a separate download. Use `event.connection(&connections)` to select by the verified event's phone number and check the business account ID when one is configured. `event.reply(&client)` validates the same IDs before building a contextual reply.

```rust,no_run
use std::path::Path;
use whatsapp_for_laravel_rust::{Message, WhatsAppConnections};
use whatsapp_for_laravel_rust::events::{InteractiveReply, MessageReceived};

async fn receive(
    event: &MessageReceived,
    connections: &WhatsAppConnections,
    audio_destination: &Path,
) -> laravel::Result<()> {
    let client = event.connection(connections)?;
    if let Some(audio) = event.message.audio() {
        // Choose a new path in a trusted directory for each message.
        client.media().with_download_limit(16 * 1024 * 1024)
            .download_to(&audio.media.id, audio_destination)
            .await?;
    }
    match event.message.interactive_reply() {
        Some(InteractiveReply::Button(reply)) if reply.id == "support" => {
            event.reply(&client)?.send(Message::text("How can we help?")).await?;
        }
        Some(InteractiveReply::List(reply)) if reply.id == "phones" => {
            event.reply(&client)?.send(Message::text("Tell us which phone interests you.")).await?;
        }
        _ => {}
    }
    if let Some(location) = event.message.location() {
        // Use coordinates only for the purpose for which the sender shared them.
        let _coordinates = (location.latitude, location.longitude);
    }
    Ok(())
}
```

Selections carry untrusted IDs. Before acting on them, authenticate and authorize the sender in your application and validate the ID against the expected choices. Use `original_message_id()` for reply context and `template_quick_reply()` for template button payloads. Recognized messages expose `raw()` for unmodeled fields. Unknown or malformed items preserve raw JSON in their existing unknown events. Treat these payloads and shared contacts as customer data. [Laravel Rust events](https://laravel.com/rust/docs/events)

### Acknowledgement and duplicates

The provider waits for native event dispatch in entry and change order, with messages before statuses in each change. It returns 200 when all dispatches finish. A listener error stops processing and returns 500 without returning the listener's error details. Meta retries unsuccessful delivery for up to seven days. Earlier successful listeners can run again on replay. Separate deliveries can be duplicated or arrive out of order. Design listeners for safe replay, including any outbound side effects. [Meta webhook retries](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/overview)

For custom intake, disable the built-in routes and use `VerifiedWebhook::from_signed_body` with bounded raw bytes. Use `into_events` to persist or deduplicate events before acknowledging them. The package's default handler keeps no durable state.

### Run the chatbot example

Copy `.env.example` to `.env`. Set the Meta values, enable webhooks, and run the example.

```sh
cargo run --example chatbot
```

The support bot shows a two-button menu, sends a support-hours document, requests a delivery location, reacts to a shared location, and acknowledges downloaded audio. It selects the connection for each incoming event. Use a dedicated Meta test phone number and test recipient. The example exposes `GET /up` for a local health check.

## Handle errors

Branch on `Error` or use `is_authentication_failure`, `is_authorization_failure`, and `is_rate_limited`. `Error::Media` identifies the operation that failed. For a response error, `meta_error()` exposes the HTTP status, Graph code and subcode, details, trace identifier, and `Retry-After` header when present. Default formatting omits remote free-form text. Treat fields that you access explicitly as sensitive data.

For successful GETs, `Error::EmptyReadResponse` means the body was empty, `Error::InvalidReadJson` means it could not be parsed and `Error::UnexpectedReadResponse` means the response did not fit the endpoint. These errors leave `is_outcome_unknown()` false. An empty [commerce settings](docs/resources.md) array is valid and leaves both flags unknown.

For writes, `Error::Deserialization` means the response could not confirm the result. `is_outcome_unknown()` also flags network failures, timeouts and server errors. The transport disables retries and redirects. A rate limit or timeout provides no guarantee that repeating a send is safe.

## Test without Meta

Enable the `testing` feature and install the fake in a fresh Laravel application for each test. The fake uses the real serialization path and Laravel's native HTTP recording.

```rust
use whatsapp_for_laravel_rust::{Message, testing, whatsapp};

async fn exercise_test_scope() -> laravel::Result<()> {
    let fake = testing::fake();
    fake.assert_nothing_sent();
    let client = whatsapp().await?;
    client.to("5492641234567")
        .send(Message::template("order_confirmed", "es_AR"))
        .await?;
    let media = client.media();
    let image = media.upload_bytes(vec![1, 2, 3], "order.jpg", "image/jpeg").await?;
    client.to("5492641234567").send(Message::image(&image.id)).await?;
    fake.assert_sent_to("5492641234567", |message| message.is_template("order_confirmed"));
    fake.assert_sent_to("5492641234567", |message| message.is_image());
    fake.assert_media_uploaded(|upload| upload.filename() == "order.jpg");
    assert_eq!(media.download(&image.id).await?.bytes.as_ref(), &[1, 2, 3]);
    fake.assert_sent_template("order_confirmed");
    fake.assert_sent_count(2);
    Ok(())
}
```

Use `fake.assert_sent_on_connection("sales", predicate).await` for named sends. The built-in fake stores uploads within its application and enforces phone ownership for retrieval and deletion. Use `testing::fake_with` or Laravel's `http::client::fake()` to provide structured error responses or custom endpoints. Package tests use fresh application scopes and loopback servers. [Laravel Rust HTTP fakes](https://laravel.com/rust/docs/http-client#testing)

## Business management and WhatsApp Flows

Enable `management` for templates, account details, profiles, business phones, catalogs and Flows.
This example reads one page of approved templates from a named connection.

```rust,no_run
# #[cfg(feature = "management")]
async fn approved() -> laravel::Result<()> {
    let sales = whatsapp_for_laravel_rust::whatsapp().await?.connection("sales")?;
    let page = sales.templates().list()?.status("APPROVED").limit(25).fetch().await?;
    println!("Approved templates on this page: {}", page.data.len());
    Ok(())
}
```

- [Credentials, pagination, Flow lifecycle and capability matrix](docs/management.md)
- [Templates, business profiles, phones and commerce settings](docs/resources.md)
- [Product messages and Flow invitations](docs/sending-business.md)
- [Template events, inbound orders and Flow completion responses](docs/business-events.md)
- [Encrypted data exchange, public keys and rotation](docs/flow-endpoint.md)

Run `cargo run --locked --all-features --example business` to try the [offline examples](examples/business/main.rs).
They use Laravel HTTP fakes and never need a real token.

## Cargo features and limits

| Feature | Behavior |
| --- | --- |
| `media` | Enabled by default. Adds binary transfer, checksum verification, and file publication. |
| `webhooks` | Enabled by default. Adds verification, decoding, routes, and native events. |
| `management` | Adds scoped business operations, upload handles, bounded pagination and Flow administration. |
| `flow-endpoint` | Adds synchronous signed and encrypted exchange. Enables webhooks. Combine with management for key administration. |
| `testing` | Adds application-scoped WhatsApp fakes and message assertions. |
| `queue` | Adds native Laravel queued sends and, with `webhooks`, queued webhook processing. |
| `durable-inbox` | Enables `queue` and `webhooks` and adds a transactional inbox, recovery, and inbox commands. |
| `delivery-tracking` | Tracks locally observed provider acceptance and delivery on PostgreSQL and SQLite. |
| `notifications` | Adds a Laravel notification channel. Combine with `queue` for queued notifications. |

Use `--no-default-features` for outbound messaging alone. Rich message models, URL-based sends, sends using existing media IDs, and named connections are available with every feature combination. Enable `media` for file and binary operations. Group messages and unsupported inbound formats surface as unknown events. See the [roadmap](docs/roadmap.md) for upcoming work.

## Compatibility and upgrade from 0.4

| Package | Laravel Rust | Change |
| --- | --- | --- |
| 0.4 | 0.3 | Adopted the new Connection, Transaction, Query and SQL assertion interfaces |
| 0.5 | 0.3 | Adds business operations and Flows on the same provider and connections |
| 0.6 | 0.4 | Requires Laravel Rust 0.4. Public functions and events expose that version's types, so Laravel Rust 0.3 applications cannot use this release |

Keep the existing default features, provider, connection configuration and database schema.
No new credentials are required for existing sends. Review [management event routing and replay](docs/business-events.md)
before upgrading listeners. Some previously unknown records now have typed events.
Drain old workers, deploy matching worker and HTTP versions and restart workers.
The webhooks feature enables Serde JSON arbitrary precision for order prices.
Use a dedicated management credential when possible. Grant permissions only for the operations you need.

## Upgrade from 0.2

Keep your provider, connection names, and existing Cargo features. Inline acknowledgement remains the default. Enable the optional capabilities through `WhatsAppReliabilityConfig` or the environment. [Deployment profiles and migration instructions](docs/reliability.md)

## Upgrade from 0.1

Keep your existing environment variables, provider registration, message sends, and standalone client construction. The default feature set now includes media transfers. For the previous feature footprint, use `default-features = false, features = ["webhooks"]`.

Text listeners now also receive other supported message types through `MessageReceived`. Filter with `event.message.as_text()` when a listener only handles text. The original `text()` method still returns `&str` and yields an empty string for other types. If a reply client sets `business_account_id`, the webhook must include the matching entry ID. Previously, replies checked only the phone number.

## Contribute

Use English for code and documentation. Run the [validation commands](AGENTS.md) before proposing changes. Review the [architecture](docs/architecture.md) when editing provider registration, transport behavior, or webhook delivery. The project uses the [MIT license](LICENSE). Release notes are in the [changelog](CHANGELOG.md).
