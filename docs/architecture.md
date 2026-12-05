# Architecture

## Public interface

Cargo package `whatsapp-for-laravel-rust` exports `whatsapp_for_laravel_rust`.
Register `WhatsAppServiceProvider` and resolve `whatsapp().await?` or inject
`Inject<WhatsAppClient>`. `WhatsAppClient::new(ConnectionConfig::new(token, phone_number_id,
api_version))` builds a client for explicit credentials. `client.to(address)` accepts a
phone number or scoped user ID. Its builder sends `Message::text` and `Message::template`.
`client.mark_as_read(message_id)` uses the same connection.

## Laravel integration

The service provider registers the typed configuration section, the lazy container singleton,
and opt-in routes. The provider validates configuration at boot without contacting Meta.
A webhook-only application can boot without the default outbound credentials. Listeners
register with Laravel's event dispatcher and accept `laravel::event::Event<T>`. Queueable
listeners and notification channels have separate Laravel contracts and are planned for
a later release. [Laravel package development](https://laravel.com/rust/docs/packages)

The message builders and identifier validation use Rust types and Serde. Endpoint construction,
authentication, request serialization, and error mapping live behind the outbound client.
Meta owns decisions about template approval, the customer service window, and account permissions.

Within a Laravel context, the client uses the framework's pooled HTTP client. Laravel 0.2
requires an active context even for its dedicated client. Clients constructed outside Laravel
can lazily build a pooled transport through Laravel's public Reqwest re-export. A provider
client or a client constructed in scope returns an error if it loses scope. This keeps those
clients from bypassing Laravel's HTTP fakes. Both paths
share the wire format and error mapping, disable retries and redirects, and can be tested
against an application fake or a loopback endpoint. Laravel's global resolver is asynchronous,
so the helper is `whatsapp().await?`. [Laravel HTTP client](https://laravel.com/rust/docs/http-client)

## Webhook delivery

The provider registers an ungrouped route at the configured absolute path. This preserves
the path without adding the API prefix or the web group's session and CSRF middleware.
Custom global middleware still applies. The handlers use Laravel's Axum re-export to read
bounded raw bytes before any JSON extraction.

A verified envelope yields a batch of typed message and status events. The decoder preserves
unrecognized and malformed items as unknown events. Contacts are shared across a change's
events. The route awaits Laravel dispatch in order and returns 500 on the first listener error.
Earlier listeners can run again if Meta replays the delivery. For custom durable intake,
`VerifiedWebhook::from_signed_body` and `into_events` expose verified events before dispatch.

The receiving phone number ID travels with the event. The reply builder checks it against
the client's phone number before using its credentials. Account selection remains the
application's responsibility.

## Implementation checklist

- [x] Review the released Laravel framework guides and source.
- [x] Review Meta messaging, versioning, and webhook contracts and design the public interface.
- [x] Implement typed configuration, provider, outbound operations, and error mapping.
- [x] Implement authenticated batch processing and native Laravel events.
- [x] Add isolated tests, a runnable example, English documentation, and CI.
- [x] Run the full validation matrix and inspect the packaged crate.
