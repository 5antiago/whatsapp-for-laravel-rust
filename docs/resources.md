# WhatsApp business resources

Enable `management` and select a connection before making requests. The examples assume a
`WhatsAppClient` named `client`. Configure a WABA ID for account edges. A business
portfolio ID cannot replace it. Use a token limited to the intended business assets.
Meta authorizes direct template node IDs against the token. Verify ownership in your
application before accepting an ID from a user, especially with a multi-account token.

## Graph v27.0 capability matrix

M means `whatsapp_business_management`, S means `whatsapp_business_messaging`,
P means `public_profile` and C means `catalog_management`. Permissions reflect
the published endpoint requirements or the token used in Meta's examples. App review,
business asset assignment and account eligibility can also affect access.
GET requests are read-only. Retry them only with a bound. Every mutation is explicit
and submitted once. Reconcile uncertain outcomes with a read before trying again.
Lists use explicit cursor continuation when Meta supplies paging.

| Scope and endpoint | Method and input | Output | Permissions and limits |
| --- | --- | --- | --- |
| [WABA](https://developers.facebook.com/docs/graph-api/reference/whats-app-business-account/) | GET selected fields | Account, ownership type, verification, health and portfolio tier | M, S, P in Meta's example |
| [WABA/subscribed_apps](https://developers.facebook.com/docs/graph-api/reference/whats-app-business-account/subscribed_apps/) | GET | Application list | M, inspection only |
| [WABA/message_templates](https://developers.facebook.com/docs/graph-api/reference/whats-app-business-account/message_templates/) | GET with optional name, status, category and language | Template list | M |
| WABA/message_templates | POST name, language, category and components | ID, review status and category | M, submits for review |
| WABA/message_templates | DELETE name and hsm_id, or name alone | Success | M, name alone deletes all languages |
| [Template ID](https://developers.facebook.com/docs/graph-api/reference/whats-app-business-hsm/) | GET selected fields | Status, category, components, quality and rejection reason when present | M, S, P in Meta's example |
| Template ID | POST components and applicable parameter format | Success | M, edit eligibility depends on Meta |
| [WABA/phone_numbers](https://developers.facebook.com/documentation/business-messaging/whatsapp/reference/whatsapp-business-account/phone-number-management-api.md) | GET selected fields and optional account mode | Phone list | M, no registration or migration |
| [Phone ID](https://developers.facebook.com/documentation/business-messaging/whatsapp/reference/whatsapp-business-phone-number/whatsapp-business-account-phone-number-api.md) | GET selected fields | Configured phone, quality and available capabilities | M, extended fields depend on provider support |
| [Phone/whatsapp_business_profile](https://developers.facebook.com/docs/graph-api/reference/whats-app-business-profile-sanitized/) | GET selected fields or POST messaging_product and changed fields | One profile or success | M, grant S for Cloud API profile access |
| [WABA/product_catalogs](https://developers.facebook.com/docs/graph-api/reference/whats-app-business-account/product_catalogs/) | GET id and name | Linked catalog list | M, S, P, C. Linking is outside this release |
| [Phone/whatsapp_commerce_settings](https://www.postman.com/meta/whatsapp-business-platform/request/rftq09m/get-commerce-settings) | GET or [POST](https://www.postman.com/meta/whatsapp-business-platform/request/30lrpw8/set-or-update-commerce-settings) cart and/or visibility flags | Settings or success | Use a commerce-enabled account with assigned assets. Minimum scopes unspecified in the Cloud reference |

Meta's [Cloud API commerce guide](https://developers.facebook.com/documentation/business-messaging/whatsapp/catalogs/set-commerce-settings.md)
shows v27.0 examples for both operations. The [commerce endpoint reference](https://developers.facebook.com/documentation/business-messaging/whatsapp/reference/whatsapp-business-phone-number/commerce-settings-api.md)
specifies bearer authentication and query flags. Use those product-specific instructions
when the generic Graph page is inconsistent. The WABA list exposes hosting and
messaging tier when available. The selected phone exposes [throughput](https://developers.facebook.com/documentation/business-messaging/whatsapp/throughput.md)
and display name certification. Filter the list with [account mode](https://www.postman.com/meta/whatsapp-business-platform/request/o84xigu/phone-numbers).
Other provider filters and sort controls are outside this builder.

## Submit and inspect a template

```rust
use whatsapp_for_laravel_rust::management::{TemplateCategory, TemplateDefinition};

let draft = TemplateDefinition::new(
    "order_ready", "en_US", TemplateCategory::Utility,
    "Hello {{1}}, your order is ready.",
).examples(["Ada"]);
let created = client.templates().create(draft).await?;
let current = client.templates().get(&created.id).await?;
let variants = client.templates().list()?.name("order_ready").limit(25).fetch().await?;
```

Use examples in first-appearance order, including for named placeholders such as
`{{customer}}`. Keep headers and bodies in the same parameter format. Use
`TemplateHeader::Image(handle)` with a resumable upload handle for a media example.
For a copy-code template use `TemplateDefinition::authentication("login", "en_US", "Copy code", 5)`.
Other OTP modes and dynamic URL submission buttons are outside this builder.
Use synthetic samples. The serialized submission may contain sensitive data.

Wait for approval before using `Message::template`. Status webhooks or an explicit
read can establish approval. `update(&id, definition)` submits replacement components
and keeps the name, language and category. Meta may require another review.
`delete_variant(&id, name)` targets one variant. `delete_all_languages(name)`
removes every language under that name. Never automatically replay a deletion.

## Inspect and update a phone

```rust
use whatsapp_for_laravel_rust::management::{AccountMode, BusinessProfileUpdate, CommerceSettings};

let account = client.business().get().await?;
let apps = client.business().subscriptions()?.fetch().await?;
let phones = client.phone_numbers().list()?.account_mode(AccountMode::Live).fetch().await?;
let selected = client.phone_numbers().get().await?;
let profile = client.profile().get().await?;
client.profile().update(BusinessProfileUpdate::new()
    .email("support@example.org")
    .website("https://example.org")).await?;
let linked = client.commerce().catalogs()?.fetch().await?;
let settings = client.commerce().settings().await?;
if settings.is_cart_enabled == Some(true) {
    // The phone explicitly reports an enabled cart.
}
client.commerce().update_settings(CommerceSettings {
    is_catalog_visible: Some(true),
    is_cart_enabled: None,
}).await?;
```

The commerce GET makes one request. The v27.0 schema describes an array with optional boolean fields and shows a single record. This client treats an empty array as no reported settings. A missing or null flag in a recognizable record also yields `None`. Only an explicit JSON `false` yields `Some(false)`. An empty HTTP body, an unrecognized record, multiple records, alternate envelopes and string or numeric flags are errors. HTTP failures retain their status and available Meta details.

Omitted fields remain unchanged. Supplying websites replaces the website list.
Only `clear_vertical()` sends an explicit empty category, as documented by
[Meta's profile update request](https://www.postman.com/meta/whatsapp-business-platform/http-request/13382743-dfee5b96-5b4b-47e4-93e8-ae4d596f2a95).
Use `picture(handle)` with a resumable upload. The returned picture URL is for
inspection. Treat it as sensitive. Use a dedicated connection for each phone.
Registration, verification and migration are deferred to the onboarding milestone.
