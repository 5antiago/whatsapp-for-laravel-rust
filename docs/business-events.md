# Business events

Enable `webhooks` and subscribe to the relevant [Meta fields](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/overview/). Register Laravel listeners for these types from `whatsapp_for_laravel_rust::events`.

| Field | Native event |
| --- | --- |
| `message_template_status_update` | `TemplateStatusUpdated` |
| `message_template_quality_update` | `TemplateQualityUpdated` |
| `template_category_update` | `TemplateCategoryUpdated` |
| `message_template_components_update` | `TemplateComponentsUpdated` |
| `account_update` | `AccountUpdated` |
| `business_capability_update` | `BusinessCapabilityUpdated` |
| `phone_number_quality_update` | `PhoneNumberQualityUpdated` |
| `flows` | `FlowUpdated` |
| `messages` | `MessageReceived` for orders, inquiries and Flow completions |

Read `status` and optional `reason` for approval or rejection. A pending category correction can include both the current `new_category` and a future `correct_category`. Provider strings remain open to new values. The original change lives in `raw`. Treat it as sensitive. Unrecognized fields still reach `UnknownWebhookReceived`.

Account events use `business_account_id`. Multiple phones may share one account. The dispatcher checks membership against the configured WABAs without selecting a phone. When any connection has a WABA mapping, only mapped accounts can dispatch. Applications with no WABA mappings accept signed events for the app. They must authorize each account locally, as must consumers of `VerifiedWebhook::into_events`. A display number is unsuitable for credential lookup.

Inline and queued deliveries may repeat. Durable processing scopes the canonical change hash by application, WABA and optional phone. When available, entry time distinguishes repeated transitions. Without time, identical changes collapse within retention. Provider enrichment or a different timestamp may produce a new key. No migration is needed. Old serialized changes without time can still be decoded. A previously unknown change replayed with time after upgrade may dispatch again. Drain old workers before switching versions. Use idempotent listeners and follow the [retention and encryption guide](reliability.md).

## Customer messages

Read `event.message.order()` for a [reported cart](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/messages/order). Check catalog ownership, retailer IDs, quantities, stock and currency against trusted application records. Recompute prices before fulfillment. The package preserves numeric item prices with Serde JSON arbitrary precision. Use `item_price.to_string()` with a bounded decimal parser. Never use floating point for money. Read `referred_product()` for product inquiries and `raw()` for unfamiliar context.

For [Flow completions](https://developers.facebook.com/documentation/business-messaging/whatsapp/flows/reference/flowswebhooks/), read `event.message.flow_response()` and call `response.deserialize::<Feedback>()` on the submitted object. Verify the sender, account, original message ID, single-use correlation token and submitted values. A malformed Flow reply reaches `UnknownMessageReceived`. A mismatch with the application's data type returns a redacted error. Keep submissions and tokens out of logs. The synchronous encrypted data exchange protocol runs separately.

The counters `whatsapp.templates.status_updates` and `whatsapp.orders.received` count dispatch attempts, including replays.
