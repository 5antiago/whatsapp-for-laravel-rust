# Business management and WhatsApp Flows

Use `management` for remote administration. Sending products, catalogs and Flow invitations works with defaults disabled. Enable `webhooks` for order and completion messages, and `flow-endpoint` for interactive requests that need an immediate encrypted response.

## Scopes and credentials

```rust
use whatsapp_for_laravel_rust::{ConnectionConfig, WhatsAppClient};

let sales = WhatsAppClient::new(
    ConnectionConfig::new(send_token, "100001", "v27.0")
        .business_account_id("200001")
        .management_token(management_token)
)?;
let templates = sales.templates().list()?.status("APPROVED").limit(25);
let page = templates.fetch().await?;
if let Some(next) = page.next {
    let more = templates.after(next).fetch().await?;
}
```

In Laravel, put the same configuration in `WhatsAppConnectionsConfig` and resolve
`whatsapp().await?.connection("sales")?`. A dynamic client can use a management-only
token in the first argument when it never sends messages. The constructor still
needs the phone ID. If you set a separate management token, management operations
use it exclusively, including public key registration. A denied request never tries
the other token. The send limiter applies only to message sends. Set independent
administrative budgets in the caller.

A WABA ID scopes collections. Phone-specific operations select the configured phone.
Template, catalog and Flow IDs obtained from WABA collections and creation responses
retain the WABA in memory. Using a bound ID with a different or missing account fails
before I/O. Serialization stores only the Graph ID. Persist the owner separately.
Node operations take explicit template or Flow IDs. **Authorize those IDs in your
application** before making requests. Graph authorizes them against the token,
which can cover several WABAs. Use separate asset-restricted credentials, derive
IDs from trusted tenant records and never pass a customer-supplied ID directly.
An app ID is needed for upload sessions. Business portfolio, phone, WABA, catalog,
Flow, template, media and retailer IDs serve different purposes.

`List::fetch` reads one page. Page sizes range from 1 to 100. A cursor belongs
to its direction, query, resource and connection. Pass `page.previous` to
`before` for a supported backward edge. No provider URL is followed. A next
or previous link signals availability only. Use `collect(250)` to read up to
250 records forward. The helper rejects cycles and requests over 10,000 items.
It stops after 100 requests even for empty pages. A response exceeding 2 MiB fails.
For large objects, request smaller pages.

## Graph v27.0 capabilities

See the [account, template, profile, phone and commerce matrix](resources.md),
[commerce and Flow sends](sending-business.md) and [business events](business-events.md).
The following rows complete the matrix. M denotes `whatsapp_business_management`
and S denotes `whatsapp_business_messaging`. Check app access and asset assignments
in addition to the scopes. The package passes your Graph version through.
These contracts use Meta's current reference and official examples. Older and future
versions and tenant eligibility have not been certified.

| Operation | Method and scope | Input and output | Permission and behavior |
| --- | --- | --- | --- |
| List Flows | GET WABA/flows | Cursor page of Flows | M, read |
| Draft | POST WABA/flows | Name and category list to Flow ID | M, creates once |
| Inspect | GET Flow ID | Selected status, health, versions and validation details | M, read |
| Preview | GET Flow ID | preview.invalidate(false) to temporary URL | M, sensitive, no link invalidation |
| Edit | POST Flow ID | Name or endpoint_uri to success | M, partial metadata support |
| Assets | GET Flow ID/assets | Cursor page of metadata | M, no automatic downloads |
| Definition | POST Flow ID/assets | Multipart file, name and FLOW_JSON to validation result | M, replaces draft content |
| Publish | POST Flow ID/publish | Success | M, irreversible |
| Deprecate | POST Flow ID/deprecate | Success | M, irreversible retirement |
| Delete draft | DELETE Flow ID | Success | M, irreversible, draft only |
| Public key | GET or POST Phone ID/whatsapp_business_encryption | PEM and signature status or business_public_key to success | S, system user, POST replaces key |
| Start upload | POST App ID/uploads | file_name, file_length and file_type to session ID | User access token, creates session |
| Upload bytes | POST upload session | OAuth header and file_offset 0 to resource handle | User access token, single bounded write |

All mutations require explicit calls. The transport disables retries and redirects.
Local validation errors precede I/O. Inspect `error.meta_error()` for provider code,
trace and details, `is_authorization_failure()` for permission failures and
`is_outcome_unknown()` after a timeout, network failure, invalid success or server error.
Reconcile uncertain mutations with a read before retrying. There is no exactly-once
guarantee. Treat remote details and returned resources as sensitive even after token
redaction. Read-only diagnostics include `whatsapp:doctor` locally. Call
`templates().get`, `flows().get` or `flow_key` explicitly for remote evidence.

Use `client.upload_handle(&app_id, "cover.jpg", "image/jpeg", bytes).await?`
for an example or profile photo. This implements the two-step
[resumable upload protocol](https://developers.facebook.com/docs/graph-api/guides/upload)
with one in-memory write. It accepts JPEG and PNG up to 5 MiB, PDF and MP4 up to
16 MiB. Validate actual content and profile photo requirements first. Interrupted
uploads require reconciliation. No resume loop or general hosting is included.

## Draft to publication

Run `cargo run --locked --all-features --example business` to use the
[offline example](../examples/business/main.rs). It uses Laravel HTTP fakes,
a synthetic store and [feedback JSON](../examples/business/feedback.json).
The sample approval response, prices and tokens have no production authority.
For custom tests pass overrides to `testing::fake_with` before
`testing::business_fixtures`. The fixtures are static. Use Laravel response sequences
for pagination, validation failures and lifecycle changes.

1. Create a draft with `client.flows().create("feedback", FlowCategory::Survey).await?`.
2. Load `FlowDefinition::from_file(path).await?` or call `FlowDefinition::new(&value)?`
   with any serializable structure. Local checks cover version, screens and a 1 MiB limit.
   Flow JSON, data API 3.0, message version 3 and Graph v27.0 are separate contracts.
3. Call `upload_json(&id, definition)`. Check both `success` and `validation_errors`.
   Meta compiles the document. Fix all findings and inspect `get(&id)` and
   `preview(&id)`. Anyone with the temporary preview link may see the draft.
4. Send in draft mode to a test recipient. Review on a device. For dynamic data
   configure a controlled HTTPS route with `set_endpoint(&id, url)` and follow
   [the encryption guide](flow-endpoint.md).
5. After explicit approval call `client.flows().publish(&id).await?` and remove
   `.draft()` from invitations. Meta decides eligibility. Published resources
   cannot be deleted or freely edited. Create a replacement and explicitly
   deprecate the old Flow when ready.

[Meta Flow management](https://developers.facebook.com/documentation/business-messaging/whatsapp/flows/reference/flowsapi)
and [Meta Postman workspace](https://www.postman.com/meta/whatsapp-business-platform/overview)
describe additional operations. OAuth, signup, portfolio management, number lifecycle,
catalog linking, inventory and payments remain outside the package.
