# Changelog

## 0.6.0

- Require Laravel Rust 0.4. This release is incompatible with applications on Laravel Rust 0.3 because public functions and events expose re-exported framework types (`laravel::Result`, `laravel::event::Event`).

## 0.5.1

- Send the complete formatted contact name as `first_name` when no component was supplied. Reject blank names and blank explicit components before sending or queueing.
- Return two unknown flags for an empty commerce settings array. Keep malformed responses, multiple records and HTTP failures visible to callers.
- Distinguish empty, invalid JSON and unexpected GET responses from inconclusive writes. Applications matching `Error::Deserialization` on reads should handle the new read errors described in the [README](README.md).

## 0.5.0

- Add optional management operations for templates, WABA details, subscribed apps, profiles, phone numbers, catalogs, commerce settings and upload handles. Pagination is explicit and bounded.
- Add product, catalog and Flow messages, order data, Flow submissions and account-scoped Laravel events. Queued and durable processing retain the existing schema.
- Manage drafts, Flow JSON, validation, previews, publication and retirement. The optional encrypted endpoint uses a separate synchronous route with an application-supplied replay guard.
- Keep Laravel Rust 0.3, Rust 1.99 and the default features. See the [release notes](docs/release-0.5.md) and [capability matrix](docs/management.md) for access requirements and provider limitations.

## 0.4.0

- Require Laravel Rust 0.3. Database access uses `Connection`, `Transaction`, `Query`, and `laravel::db::AssertSqlSafe` in place of `AnyConnection`, `AnyTransaction`, `AnyQuery`, and `laravel::db::sqlx::AssertSqlSafe`.

## 0.3.0

- Add optional queued and durable webhook processing. The durable inbox commits verified events before acknowledgement and recovers undelivered jobs or expired claims.
- Track API acceptance and provider status on PostgreSQL and SQLite. Preserve Meta's acceptance response if local delivery tracking fails.
- Queue encrypted outbound messages with Laravel. Add the native WhatsApp notification channel, correlation IDs, and configurable per-phone send limits.
- Add operational commands, optional webhook payload encryption, structured tracing, and recorder-based metrics.
- Preserve inline webhooks and the existing default features. See the [reliability deployment guide](docs/reliability.md).

## 0.2.0

- Send images, video, audio and voice, documents, stickers, locations, contacts, reactions, reply buttons, lists, and location requests.
- Upload, retrieve, download, and delete media using the selected phone. Downloads enforce byte limits, verify available checksums, and preserve existing destination files.
- Configure multiple business phones with separate tokens, Graph versions, and timeouts. Resolve the receiving phone directly from a verified event.
- Receive rich messages and interactive replies through the existing `MessageReceived` event. Unknown webhook items retain raw payloads.
- Test rich sends and media with Laravel HTTP fakes. The chatbot example handles buttons, documents, audio, and location.
- Enable `media` by default. See the [upgrade guide](README.md#upgrade-from-01) for the listener and reply behavior changes.

## 0.1.0

- Register a Laravel provider with a typed configuration section and a default client.
- Send text and approved templates, reply to messages, and submit read receipts.
- Verify signed webhook batches and dispatch native Laravel events for messages and statuses.
- Use independent account clients and application-scoped test fakes.
