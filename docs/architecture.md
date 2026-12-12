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
register with Laravel's event dispatcher and accept `laravel::event::Event<T>`. The provider also registers optional native queue jobs, package migrations,
console commands, and a recovery task. [Laravel package development](https://laravel.com/rust/docs/packages)

The message builders and identifier validation use Rust types and Serde. Message modules
validate the local payload and serialize Meta's wire format. The client selects the recipient,
endpoint, and credentials and decodes the result. The provider owns Laravel composition.
Meta owns decisions about template approval, the customer service window, and account permissions.

Within a Laravel context, the client uses the framework's pooled HTTP client. Laravel Rust 0.3
requires an active context even for its dedicated client. Clients constructed outside Laravel
can lazily build a pooled transport through Laravel's public Reqwest re-export. A provider
client or a client constructed in scope returns an error if it loses scope. This keeps those
clients from bypassing Laravel's HTTP fakes. Both paths
share the wire format and error mapping, disable retries and redirects, and can be tested
against an application fake or a loopback endpoint. Laravel's global resolver is asynchronous,
so the helper is `whatsapp().await?`. [Laravel HTTP client](https://laravel.com/rust/docs/http-client)

## Business management and Flows

The optional management module borrows the selected client. It uses that client's pooled
transport, deadline, base URL and Graph version. A management token overrides only the
credential on administrative requests. The provider performs no remote checks or mutations.
Typed resource methods own Graph paths and query fields. The private Graph adapter caps
responses, maps remote failures and records duration and failure counts. Cursor continuations
use a weak reference to the connection and preserve the query and direction. The adapter
never dereferences paging, asset or preview URLs.

Template definitions, template resources and outbound template messages have distinct types.
Commerce and Flow invitations pass through the existing message serializer, queue,
notifications and delivery tracker. Meta decides approval, lifecycle transitions and
account capabilities. Order lines and Flow submissions carry untrusted values into
MessageReceived. Management changes can have an account without a phone. The decoder
retains the normalized change and its optional entry time for worker dispatch.

Encrypted data exchange uses a dedicated application route. The flow_endpoint module
verifies and decrypts a bounded request, asks the application to claim the key/IV digest,
invokes the async handler when necessary and encrypts the response. Each trusted route
selects its own private key. This interface is independent of Graph management and
the transactional inbox. [Deployment and rotation](flow-endpoint.md)

## Media transport

The optional media module uses the selected client's transport and Graph version. Under
Laravel it streams multipart files through `Attachment::from_path`. Binary responses use
`PendingRequest::stream`. Laravel Rust 0.3 supports paths and bytes for multipart attachments.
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
network requests. Sender contacts are shared across a change's events. The HTTP adapter
authenticates original bytes before handing the normalized events to the selected mode.
`VerifiedWebhook::from_signed_body` and `into_events` expose the existing verified decoder
for custom routes. Webhook and outbound message modules own Meta wire data.

The receiving phone number and business account IDs travel with the event.
`MessageReceived::connection` resolves the phone against the registry and checks a configured
business account ID. The reply builder repeats the identity check for explicitly supplied
clients. Webhook verification uses one configured app secret. Applications with separate
Meta apps can select secrets by trusted callback route before calling `VerifiedWebhook`.

## Transactional inbox

Queued mode submits the normalized events to Laravel. Durable mode writes all events in a
single transaction first. It stores one row per event under a unique application and event
key. The versioned key includes account and receiving phone metadata. Message keys identify
provider messages. Status keys also include the provider state and timestamp, plus group
participant and numeric failure code when present. Events without enough stable identity
use a hash of canonical JSON. If Meta enriches an unrecognized event between attempts, it
can produce a different fingerprint. Unknown events never choose an outbound client from
unconfigured metadata.

The inbox row also records dispatch eligibility. Recovery makes bounded, indexed claims
for queue submission. Workers use a separate conditional update to obtain a live processing
lease. Each claim advances the row generation, and completion requires both that generation
and the unexpired lease. The database clock coordinates leases across processes. The job
closes the claim write before invoking Laravel listeners. Retry delays and terminal errors
persist on the inbox row. A process that dies after invoking a listener can leave an
external side effect even though its replacement must repeat the event.

Pruning removes the payload before removing the terminal deduplication key. Processed and
failed payloads have separate retention. The store uses PostgreSQL or SQLite and binds
application input in all queries. Laravel supplies jobs, scheduling, migration registration,
and scoped testing. [Reliability deployment guide](reliability.md)

## Outbound jobs and delivery tracking

The typed send builders validate the message, recipient, and media ownership before
queueing. The job encrypts the request data, carries the expected connection identity,
and resolves credentials in the worker. The job uses a single Laravel attempt. A
short delayed successor is possible only when the local limiter blocks the request.
The notification channel reuses this path for `queue_to`. Synchronous notifications
send through the same client.

Delivery tracking runs after accepted sends and before verified status event dispatch.
The same SQL transaction writes append-only observations and updates the message milestones.
An upsert serializes writers for each application, phone, connection, and provider message
ID. Positive read or delivery evidence survives delayed sent events and contradictory
failures. Missing observations are exposed as missing fields. The tracker stores no
outbound message body or recipient number.

## Tests

Laravel HTTP fakes capture serialized requests and multipart fields within the current
application. The WhatsApp media fake uses an app-local store. Loopback tests exercise actual
multipart encoding, authorization, chunk limits, URL refresh, and redirect rejection.
Signed fixtures exercise mixed incoming batches through the same decoder and Laravel dispatch
used by the provider.
