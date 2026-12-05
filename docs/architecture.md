# Architecture

## Public interface

Cargo package `whatsapp-for-laravel-rust` exports `whatsapp_for_laravel_rust`.
Register `WhatsAppServiceProvider` and resolve `whatsapp().await?` or inject
`Inject<WhatsAppClient>`. `WhatsAppClient::new(ConnectionConfig::new(token, phone_number_id,
api_version))` builds a client for explicit credentials. `client.to(address)` accepts a
phone number or scoped user ID. Its builder accepts text, templates, media, locations,
contacts, reactions, and interactive messages. Read receipts and media operations use the
same connection.

## Laravel integration

The service provider registers typed configuration, container singletons, and opt-in routes.
It builds and validates the immutable connection registry at boot without contacting Meta.
The default client resolves from the registry. A distinct client handle and transport own each
connection's endpoint, timeout, and token. Clones of a client reuse its connection pool.
A webhook-only application can boot without the default outbound credentials. Listeners
register with Laravel's event dispatcher and accept `laravel::event::Event<T>`. Queueable
listeners and notification channels have separate Laravel contracts and are planned for
a later release. [Laravel package development](https://laravel.com/rust/docs/packages)

The message builders and identifier validation use Rust types and Serde. Message modules
validate the local payload and serialize Meta's wire format. The client selects the recipient,
endpoint, and credentials and decodes the result. The provider owns Laravel composition.
Meta owns decisions about template approval, the customer service window, and account permissions.

Within a Laravel context, the client uses the framework's pooled HTTP client. Laravel 0.2
requires an active context even for its dedicated client. Clients constructed outside Laravel
can lazily build a pooled transport through Laravel's public Reqwest re-export. A provider
client or a client constructed in scope returns an error if it loses scope. This keeps those
clients from bypassing Laravel's HTTP fakes. Both paths
share the wire format and error mapping, disable retries and redirects, and can be tested
against an application fake or a loopback endpoint. Laravel's global resolver is asynchronous,
so the helper is `whatsapp().await?`. [Laravel HTTP client](https://laravel.com/rust/docs/http-client)

## Media transport

The optional media module uses the selected client's transport and Graph version. Under
Laravel it streams multipart files through `Attachment::from_path`. Binary responses use
`PendingRequest::stream`. Laravel 0.2 supports paths and bytes for multipart attachments.
The standalone adapter uses the same Reqwest version through Laravel's facade. Neither
adapter retries an upload or follows a redirect.

The client puts its phone number in the media retrieval and deletion query. IDs from uploads,
metadata, and verified webhooks also retain the owning phone in memory. The client checks
that ownership before a media request or send. Graph's string representation carries the ID.

A content request accepts the documented Meta HTTPS attachment URL. An explicitly configured
HTTP loopback endpoint can serve its own origin for tests. The content transfer counts bytes
before writing them and checks the declared length and SHA-256. A 404 on the content request
triggers one metadata refresh before any bytes are written. File downloads stage bytes in the
destination directory. A successful transfer publishes via a no-overwrite operation. A failed
transfer removes the staged file. The application supplies the local path.

## Webhook delivery

The provider registers an ungrouped route at the configured absolute path. This preserves
the path without adding the API prefix or the web group's session and CSRF middleware.
Custom global middleware still applies. The handlers use Laravel's Axum re-export to read
bounded raw bytes before any JSON extraction.

A verified envelope yields a batch of typed message and status events. The decoder preserves
unrecognized and malformed items as unknown events. Rich content lives in a single
`IncomingContent` value under `MessageReceived`. Media references decode without making
network requests. Sender contacts are shared across a change's events. The route awaits
Laravel dispatch in order and returns 500 on the first listener error.
Earlier listeners can run again if Meta replays the delivery. For custom durable intake,
`VerifiedWebhook::from_signed_body` and `into_events` expose verified events before dispatch.

The receiving phone number and business account IDs travel with the event.
`MessageReceived::connection` resolves the phone against the registry and checks a configured
business account ID. The reply builder repeats the identity check for explicitly supplied
clients. Webhook verification uses one configured app secret. Applications with separate
Meta apps can select secrets by trusted callback route before calling `VerifiedWebhook`.

## Tests

Laravel HTTP fakes capture serialized requests and multipart fields within the current
application. The WhatsApp media fake uses an app-local store. Loopback tests exercise actual
multipart encoding, authorization, chunk limits, URL refresh, and redirect rejection.
Signed fixtures exercise mixed incoming batches through the same decoder and Laravel dispatch
used by the provider.
