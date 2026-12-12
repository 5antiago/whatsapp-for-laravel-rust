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

const COMMERCE: &str = "https://graph.facebook.com/v27.0/123/whatsapp_commerce_settings*";

#[laravel::test(app=app)]
async fn an_empty_profile_still_requires_a_record() {
    let http = client::fake()
        .with("*", json!({"data":[]}))
        .prevent_stray_requests();
    let error = account().profile().get().await.err().unwrap();
    assert!(!error.is_outcome_unknown());
    http.assert_sent_count(1);
}

#[laravel::test(app=app)]
async fn commerce_preserves_http_errors_without_exposing_remote_text() {
    let http = client::fake()
        .with(
            COMMERCE,
            client::sequence()
                .push(client::response().status(403).json(json!({"error":{
                    "code":10, "message":"private-name", "error_data":{"details":"test-token"}
                }})))
                .push(client::response().status(502).body("private-name")),
        )
        .prevent_stray_requests();
    let client = account();
    let denied = client.commerce().settings().await.err().unwrap();
    assert!(denied.is_authorization_failure());
    let meta = denied.meta_error().unwrap();
    assert_eq!(meta.code, Some(10));
    assert_eq!(meta.message.as_deref(), Some("private-name"));
    assert_eq!(meta.details.as_ref().unwrap()["details"], "[redacted]");
    let gateway = client.commerce().settings().await.err().unwrap();
    assert_eq!(gateway.meta_error().unwrap().status, 502);
    for secret in ["test-token", "private-name"] {
        assert!(!format!("{denied} {denied:?} {gateway} {gateway:?}").contains(secret));
    }
    http.assert_sent_count(2);
}

#[laravel::test(app=app)]
async fn commerce_rejects_ambiguous_records_and_undocumented_wire_types() {
    let invalid = [
        json!({"data":[{},{}]}),
        json!({"is_cart_enabled":true,"is_catalog_visible":false}),
        json!({"data":{"is_cart_enabled":true,"is_catalog_visible":false}}),
        json!({"data":[{"is_cart_enabled":1}]}),
        json!({"data":[{"is_catalog_visible":"false"}]}),
        json!({"data":[{"is_cart_enabled":"1"}]}),
        json!({"data":[null]}),
        json!({"data":[[true,false]]}),
        json!({"data":[{"unrelated":true}]}),
        json!({"error":{"code":10},"data":[]}),
        json!([[]]),
        json!({}),
    ];
    let responses = invalid
        .iter()
        .fold(client::sequence(), |seq, body| seq.push(body.clone()));
    let http = client::fake()
        .with(COMMERCE, responses)
        .prevent_stray_requests();
    let client = account();
    for body in &invalid {
        let error = client
            .commerce()
            .settings()
            .await
            .err()
            .expect("invalid response");
        assert!(!error.is_outcome_unknown(), "{body}");
    }
    http.assert_sent_count(invalid.len());
}

#[laravel::test(app=app)]
async fn commerce_distinguishes_empty_invalid_and_unexpected_reads_from_uncertain_writes() {
    let http = client::fake()
        .with(
            COMMERCE,
            client::sequence()
                .push(client::response().status(204))
                .push(client::response().body("{\"private-name\":"))
                .push(json!({"data":null}))
                .push(client::response().body("private-name")),
        )
        .prevent_stray_requests();
    let client = account();
    for reason in ["empty", "invalid JSON", "unexpected"] {
        let error = client.commerce().settings().await.err().unwrap();
        assert!(!error.is_outcome_unknown());
        assert!(error.to_string().contains(reason), "{error}");
        assert!(!format!("{error} {error:?}").contains("private-name"));
    }
    let write = client
        .commerce()
        .update_settings(CommerceSettings {
            is_cart_enabled: Some(true),
            is_catalog_visible: None,
        })
        .await
        .unwrap_err();
    assert!(write.is_outcome_unknown());
    assert!(!format!("{write} {write:?}").contains("private-name"));
    http.assert_sent_count(4);
}

#[laravel::test(app=app)]
async fn commerce_preserves_unknown_flags_in_a_single_read() {
    let http = client::fake().with(COMMERCE, client::sequence()
        .push(json!({"data":[]}))
        .push(json!({"data":[{"id":"123","is_cart_enabled":true,"is_catalog_visible":false}]}))
        .push(json!({"data":[{"is_cart_enabled":true}]}))
        .push(json!({"data":[{"is_cart_enabled":null,"is_catalog_visible":null}]}))
        .push(json!({"data":[{"id":"123"}]}))
    ).prevent_stray_requests();
    let client = account();
    for expected in [
        (None, None),
        (Some(true), Some(false)),
        (Some(true), None),
        (None, None),
        (None, None),
    ] {
        let settings = client.commerce().settings().await.unwrap();
        assert_eq!(
            (settings.is_cart_enabled, settings.is_catalog_visible),
            expected
        );
    }
    http.assert_sent_count(5);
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
