# Sending commerce and Flow messages

These builders are available with defaults disabled. They use the selected phone's
`POST /{phone-id}/messages` and `whatsapp_business_messaging` permission. They use
the same validation, delivery tracking, notifications, encrypted queue and
application HTTP fakes as existing interactive messages. A send makes no catalog
or Flow lookup. Treat a timeout as an uncertain outcome.

```rust
use whatsapp_for_laravel_rust::{CatalogId, Error, FlowId, Message, ProductRetailerId, ProductSection};

fn invitations() -> Result<Vec<Message>, Error> {
    let catalog = CatalogId::new("1234")?;
    let sku = ProductRetailerId::new("SKU-100")?;
    Ok(vec![
        Message::product(catalog.clone(), sku.clone()).body("In stock").into(),
        Message::products(catalog)
            .header("Shop").body("Choose an item")
            .section(ProductSection::new("Plants").product(sku.clone()))
            .into(),
        Message::catalog("Browse our catalog").thumbnail(sku).into(),
        Message::flow(FlowId::new("8765")?)
            .body("How did we do?").cta("Give feedback")
            .navigate_with("START", serde_json::json!({"locale": "en"}))
            .into(),
    ])
}
```

Send a message with `client.to(customer).send(message).await?` during the
service window. Meta checks account eligibility, product visibility and stock.
Connect inventory in Commerce Manager first. Lists require a header, body and
one to ten titled sections with at most thirty products in total.
For approved templates use `Message::template(name, language).button(0, parameter)`
with `ButtonParameter::Catalog(sku)`, `ButtonParameter::Products {
thumbnail_product_retailer_id: sku, sections }` or `ButtonParameter::Flow {
flow_token, flow_action_data }`. Match the approved button index for Flows.

`Message::flow_named(name)` selects a Flow by its current name. Protocol version
3 refers to the invitation, independently of Graph, Flow JSON and data API
versions. The default opens the published Flow at its entry screen. Use
`.draft()` for testing. Choose `.navigate(screen)`, `.navigate_with(screen, data)`
with a nonempty JSON object, or `.data_exchange()` for endpoint initialization.
The last choice replaces the previous one. Use a short CTA without emoji.
Set `.token(opaque_id)` to correlate a response with server-side state.
Use unpredictable, expiring values bound to the intended customer and phone.
Never include secrets or personal data. Verify any returned token and submitted
values before taking action.

See Meta's [commerce guide](https://developers.facebook.com/docs/whatsapp/guides/commerce-guides/share-products-with-customers/),
[catalog templates](https://developers.facebook.com/documentation/business-messaging/whatsapp/catalogs/catalog-template-messages),
[multi-product templates](https://developers.facebook.com/documentation/business-messaging/whatsapp/catalogs/mpm-template-messages)
and [Flow invitations](https://developers.facebook.com/documentation/business-messaging/whatsapp/flows/guides/sendingaflow/).
