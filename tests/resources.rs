#![cfg(feature = "management")]

use laravel::{
    Application,
    http::{Method, client},
};
use serde_json::json;
use whatsapp_for_laravel_rust::{ConnectionConfig, UploadHandle, WhatsAppClient, management::*};

fn app() -> Application {
    Application::configure().create()
}
fn account() -> WhatsAppClient {
    WhatsAppClient::new(
        ConnectionConfig::new("test-token", "123", "v27.0").business_account_id("456"),
    )
    .unwrap()
}
fn utility(text: &str) -> TemplateDefinition {
    TemplateDefinition::new("order_ready", "en_US", TemplateCategory::Utility, text)
}

#[test]
fn template_examples_are_bound_to_the_right_component_and_format() {
    let payload = utility("Hello {{name}}, your order is ready.")
        .examples(["Ada"])
        .header(TemplateHeader::Image(
            UploadHandle::new("4:example-handle").unwrap(),
        ))
        .payload()
        .unwrap();
    assert_eq!(payload["parameter_format"], "NAMED");
    assert_eq!(
        payload["components"][0]["example"],
        json!({"header_handle":["4:example-handle"]})
    );
    assert_eq!(
        payload["components"][1]["example"],
        json!({"body_text_named_params":[{"param_name":"name","example":"Ada"}]})
    );
    assert_eq!(
        utility("Order {{1}} is ready.")
            .examples(["ABC"])
            .payload()
            .unwrap()["components"][0]["example"],
        json!({"body_text":[["ABC"]]})
    );
    assert!(
        utility("Order {{2}} is ready.")
            .examples(["ABC"])
            .payload()
            .is_err()
    );
    assert!(utility("Order {{1}} is ready.").payload().is_err());
    assert!(
        utility("Hello {{name}} {{1}}")
            .examples(["A", "B"])
            .payload()
            .is_err()
    );
    assert!(
        utility("Products")
            .button(TemplateButton::Catalog)
            .payload()
            .is_err()
    );
    assert!(
        TemplateDefinition::new("otp", "en", TemplateCategory::Authentication, "Free text")
            .payload()
            .is_err()
    );
    let otp = TemplateDefinition::authentication("otp", "en", "Copy code", 5)
        .payload()
        .unwrap();
    assert_eq!(otp["components"][2]["buttons"][0]["otp_type"], "COPY_CODE");
}

#[laravel::test(app=app)]
async fn template_mutations_use_distinct_resources_and_deletion_scopes() {
    let http = client::fake()
        .with(
            "https://graph.facebook.com/v27.0/*",
            client::sequence()
                .push(json!({"id":"789","status":"PENDING","category":"UTILITY"}))
                .push(json!({"success":true}))
                .push(json!({"success":true}))
                .push(json!({"success":true})),
        )
        .prevent_stray_requests();
    let client = account();
    let templates = client.templates();
    let created = templates.create(utility("Order ready")).await.unwrap();
    assert_eq!(created.status.as_deref(), Some("PENDING"));
    templates
        .update(&created.id, utility("Ready to collect"))
        .await
        .unwrap();
    templates
        .delete_variant(&created.id, "order_ready")
        .await
        .unwrap();
    templates.delete_all_languages("order_ready").await.unwrap();
    let sent = http.sent();
    assert!(sent[0].url().ends_with("/456/message_templates"));
    assert_eq!(sent[0].data()["name"], "order_ready");
    assert!(sent[1].url().ends_with("/789"));
    assert_eq!(
        sent[1].data(),
        json!({"components":[{"type":"BODY","text":"Ready to collect"}]})
    );
    assert_eq!(sent[2].method(), Method::DELETE);
    assert!(sent[2].url().contains("hsm_id=789"));
    assert!(sent[2].url().contains("name=order_ready"));
    assert!(
        sent[3]
            .url()
            .ends_with("/456/message_templates?name=order_ready")
    );
}

#[laravel::test(app=app)]
async fn profile_patch_preserves_unrelated_fields() {
    let http = client::fake()
        .with(
            "https://graph.facebook.com/v27.0/123/whatsapp_business_profile*",
            client::sequence()
                .push(json!({"data":[{"email":"store@example.org"}]}))
                .push(json!({"success":true}))
                .push(json!({"success":true})),
        )
        .prevent_stray_requests();
    let client = account();
    let profile = client.profile();
    assert_eq!(
        profile.get().await.unwrap().email.as_deref(),
        Some("store@example.org")
    );
    profile
        .update(BusinessProfileUpdate::new().description("A store"))
        .await
        .unwrap();
    profile
        .update(
            BusinessProfileUpdate::new()
                .clear_vertical()
                .picture(UploadHandle::new("4:example-handle").unwrap()),
        )
        .await
        .unwrap();
    for patch in [
        BusinessProfileUpdate::new(),
        BusinessProfileUpdate::new().website("file:///secret"),
        BusinessProfileUpdate::new().about("a".repeat(140)),
        BusinessProfileUpdate::new().vertical(""),
    ] {
        assert!(profile.update(patch).await.is_err());
    }
    let sent = http.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(
        sent[1].data(),
        json!({"messaging_product":"whatsapp","description":"A store"})
    );
    assert_eq!(
        sent[2].data(),
        json!({"messaging_product":"whatsapp","vertical":"","profile_picture_handle":"4:example-handle"})
    );
}

#[laravel::test(app=app)]
async fn commerce_and_phone_reads_preserve_unknown_codes_and_missing_fields() {
    let http = client::fake()
        .with(
            "https://graph.facebook.com/v27.0/*",
            client::sequence()
                .push(json!({"id":"456","status":"FUTURE"}))
                .push(json!({"data":[{"id":"123","quality_rating":"FUTURE","account_mode":"LIVE","host_platform":"CLOUD_API"}]}))
                .push(json!({"data":[{"id":"999"}]}))
                .push(json!({"data":[{"is_cart_enabled":false}]}))
                .push(json!({"success":true})),
        )
        .prevent_stray_requests();
    let client = account();
    let business = client.business().get().await.unwrap();
    assert_eq!(business.status.as_deref(), Some("FUTURE"));
    assert!(business.business_verification_status.is_none());
    let phones = client
        .phone_numbers()
        .list()
        .unwrap()
        .account_mode(AccountMode::Live)
        .fetch()
        .await
        .unwrap();
    assert_eq!(phones.data[0].quality_rating.as_deref(), Some("FUTURE"));
    let catalogs = client.commerce().catalogs().unwrap().fetch().await.unwrap();
    assert_eq!(catalogs.data[0].id.as_str(), "999");
    let settings = client.commerce().settings().await.unwrap();
    assert_eq!(settings.is_cart_enabled, Some(false));
    assert!(settings.is_catalog_visible.is_none());
    client
        .commerce()
        .update_settings(CommerceSettings {
            is_cart_enabled: Some(true),
            is_catalog_visible: None,
        })
        .await
        .unwrap();
    let sent = http.sent();
    assert!(sent[1].url().contains("/456/phone_numbers"));
    let url = url::Url::parse(sent[1].url()).unwrap();
    let (_, filter) = url
        .query_pairs()
        .find(|(key, _)| key == "filtering")
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&filter).unwrap(),
        json!([{"field":"account_mode","operator":"EQUAL","value":"LIVE"}])
    );
    assert_eq!(phones.data[0].platform_type.as_deref(), Some("CLOUD_API"));
    assert!(sent[2].url().contains("/456/product_catalogs"));
    assert!(sent[3].url().ends_with("/123/whatsapp_commerce_settings"));
    assert!(
        sent[4]
            .url()
            .ends_with("/123/whatsapp_commerce_settings?is_cart_enabled=true")
    );
}

#[laravel::test(app=app)]
async fn template_list_filters_use_graph_arrays_and_single_name() {
    let http = client::fake()
        .with(
            "https://graph.facebook.com/v27.0/456/message_templates?*",
            json!({"data":[]}),
        )
        .prevent_stray_requests();
    account()
        .templates()
        .list()
        .unwrap()
        .name("order_ready")
        .language("en_US")
        .category(TemplateCategory::Utility)
        .status("PENDING")
        .status("APPROVED")
        .fetch()
        .await
        .unwrap();
    let sent = http.sent();
    let url = url::Url::parse(sent[0].url()).unwrap();
    let filters = url
        .query_pairs()
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(filters["name"], "order_ready");
    assert_eq!(filters["language"], r#"["en_US"]"#);
    assert_eq!(filters["category"], r#"["UTILITY"]"#);
    assert_eq!(filters["status"], r#"["APPROVED"]"#);
    assert_eq!(url.query_pairs().filter(|(k, _)| k == "status").count(), 1);
}
