use laravel::http::{Method, client};
use serde_json::{Value, json};

/// Configure application-local Graph fixtures for one trusted phone and WABA.
/// Use with [super::fake_with]. Register overrides first for errors and additional pages.
/// The fixed sample IDs are independent of writes. This fixture does not simulate Meta review.
pub fn business_fixtures(
    mut http: client::HttpFake,
    phone: &crate::PhoneNumberId,
    waba: &crate::BusinessAccountId,
) -> client::HttpFake {
    let phone = phone.as_str();
    let account = waba.as_str();
    let template = json!({"id":"90001","name":"order_ready","language":"en_US","status":"APPROVED","category":"UTILITY"});
    let flow = json!({"id":"90002","name":"feedback","status":"DRAFT","categories":["SURVEY"],"validation_errors":[]});
    let number = json!({"id":phone,"quality_rating":"GREEN"});
    let success = json!({"success":true});
    for (path, read, write) in [
        (
            format!("{account}?*"),
            json!({"id":account,"name":"Sample business"}),
            Value::Null,
        ),
        (
            format!("{account}/phone_numbers?*"),
            json!({"data":[number]}),
            Value::Null,
        ),
        (format!("{phone}?*"), number, Value::Null),
        (
            format!("{account}/message_templates*"),
            json!({"data":[template]}),
            json!({"id":"90001","status":"PENDING"}),
        ),
        ("90001*".into(), template, success.clone()),
        (
            format!("{phone}/whatsapp_business_profile*"),
            json!({"data":[{"about":"Sample store"}]}),
            success.clone(),
        ),
        (
            format!("{account}/product_catalogs?*"),
            json!({"data":[{"id":"90003","name":"Sample catalog"}]}),
            Value::Null,
        ),
        (
            format!("{phone}/whatsapp_commerce_settings*"),
            json!({"data":[{"is_cart_enabled":true}]}),
            success.clone(),
        ),
        (
            format!("{account}/flows*"),
            json!({"data":[flow]}),
            json!({"id":"90002"}),
        ),
        (
            "90002/assets*".into(),
            json!({"data":[]}),
            json!({"success":true,"validation_errors":[]}),
        ),
        ("90002*".into(), flow, success),
    ] {
        http = http.with(
            &format!("https://graph.facebook.com/*/{path}"),
            move |req: &client::Request| {
                let data = match *req.method() {
                    Method::GET => &read,
                    Method::POST if !write.is_null() => &write,
                    Method::DELETE if !write.is_null() => {
                        return client::response().json(json!({"success":true}));
                    }
                    _ => return client::response().status(405),
                };
                client::response().json(data.clone())
            },
        );
    }
    http
}
