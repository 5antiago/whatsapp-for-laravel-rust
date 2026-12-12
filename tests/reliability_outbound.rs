#![cfg(all(
    feature = "durable-inbox",
    feature = "delivery-tracking",
    feature = "notifications"
))]

use std::time::Duration;

use laravel::Application;
use laravel::config::Env;
use laravel::config::database::ConnectionConfig as DatabaseConnection;
use laravel::config::queue::DatabaseQueue;
use laravel::http::client;
use laravel::notification::{self, Receives};
use laravel::testing::MakesConsoleRequests;
use serde_json::json;
use whatsapp_for_laravel_rust::deliveries::DeliveryStatus;
use whatsapp_for_laravel_rust::notifications::{WhatsAppChannel, WhatsAppNotification};
use whatsapp_for_laravel_rust::{
    ConnectionConfig, CorrelationId, Error, Message, SendQueueOptions, TrackingOutcome,
    WhatsAppConnectionsConfig, WhatsAppId, WhatsAppReliabilityConfig, WhatsAppServiceProvider,
    whatsapp,
};

const CUSTOMER: &str = "16505551234";
const SALES_URL: &str = "https://graph.facebook.com/v27.0/101/messages";
const SUPPORT_URL: &str = "https://graph.facebook.com/v27.0/102/messages";
const SALES_TOKEN: &str = "fictional-sales-secret";
const SUPPORT_TOKEN: &str = "fictional-support-secret";
const WAMID: &str = "wamid.outbound-reliability";

mod queue_tables {
    laravel::queue::tables!();
}

fn application(track: bool, limit: u32) -> Application {
    Application::configure()
        .replace_env(Env::from_iter([
            ("APP_ENV", "testing"),
            ("CACHE_STORE", "memory"),
        ]))
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_config(move |config, _| {
            config.app.key = Some(laravel::crypt::Encrypter::generate_key(
                laravel::crypt::Cipher::Aes256Gcm,
            ));
            let mut database = DatabaseConnection::new("sqlite::memory:");
            database.max_connections = 1;
            database.idle_timeout = None;
            database.max_lifetime = None;
            config.database.default = "reliability".into();
            config.database.add_connection("reliability", database);
            config.queue.default = "messages".into();
            config
                .queue
                .add_connection("messages", DatabaseQueue::new());
            let mut settings = WhatsAppReliabilityConfig::default();
            settings.application_scope = Some("outbound-tests".into());
            settings.delivery_tracking = track;
            settings.rate_limit_per_minute = limit;
            config.set(settings);
            config.set(
                WhatsAppConnectionsConfig::new()
                    .with_default("sales")
                    .with_connection("sales", ConnectionConfig::new(SALES_TOKEN, "101", "v27.0"))
                    .with_connection(
                        "support",
                        ConnectionConfig::new(SUPPORT_TOKEN, "102", "v27.0")
                            .rate_limit_per_minute(0),
                    ),
            );
        })
        .create()
}

#[laravel::test]
async fn provider_acceptance_survives_a_local_tracking_failure_and_carries_correlation() {
    let app = application(true, 0);
    app.scope(async || {
        let http = client::fake()
            .with(SALES_URL, json!({"messages":[{"id":WAMID}]}))
            .prevent_stray_requests();
        let tracking = whatsapp()
            .await
            .unwrap()
            .to(CUSTOMER)
            .correlation_id(CorrelationId::new("notification-42").unwrap())
            .send_tracked(Message::text("Order ready"))
            .await
            .unwrap();
        assert_eq!(tracking.tracking, TrackingOutcome::Unavailable);
        assert_eq!(tracking.response.messages[0].id.as_str(), WAMID);
        http.assert_sent_count(1);
        assert_eq!(
            http.sent()[0].data()["biz_opaque_callback_data"],
            "notification-42"
        );
    })
    .await;
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        let http = client::fake()
            .with(SALES_URL, json!({"messages":[{"id":WAMID}]}))
            .prevent_stray_requests();
        let sales = whatsapp().await.unwrap();
        let result = sales
            .to(CUSTOMER)
            .send_tracked(Message::text("Order ready"))
            .await
            .unwrap();
        assert_eq!(result.tracking, TrackingOutcome::Recorded);
        assert_eq!(
            sales
                .deliveries()
                .unwrap()
                .find(WAMID)
                .await
                .unwrap()
                .unwrap()
                .status,
            DeliveryStatus::Accepted
        );
        assert!(
            sales
                .connection("support")
                .unwrap()
                .deliveries()
                .unwrap()
                .find(WAMID)
                .await
                .unwrap()
                .is_none()
        );
        http.assert_sent_count(1);
    })
    .await;
}

#[laravel::test]
async fn local_limits_are_enforced_before_transport_and_allow_a_per_phone_override() {
    let app = application(false, 1);
    app.scope(async || {
        let response = json!({"messages":[{"id":WAMID}]});
        let http = client::fake()
            .with(SALES_URL, response.clone())
            .with(SUPPORT_URL, response)
            .prevent_stray_requests();
        let sales = whatsapp().await.unwrap();
        let support = sales.connection("support").unwrap();
        sales
            .to(CUSTOMER)
            .send(Message::text("first"))
            .await
            .unwrap();
        let limit = sales
            .to(CUSTOMER)
            .send(Message::text("second"))
            .await
            .unwrap_err();
        assert!(matches!(limit, Error::LocalRateLimited { .. }));
        assert!(!limit.is_outcome_unknown());
        support
            .to(CUSTOMER)
            .send(Message::text("first"))
            .await
            .unwrap();
        support
            .to(CUSTOMER)
            .send(Message::text("second"))
            .await
            .unwrap();
        http.assert_sent_count(3);
    })
    .await;
}

#[laravel::test]
async fn a_spent_local_send_budget_reports_a_one_minute_retry() {
    let app = application(false, 1);
    app.scope(async || {
        let http = client::fake()
            .with(SALES_URL, json!({"messages":[{"id":WAMID}]}))
            .prevent_stray_requests();
        let sales = whatsapp().await.unwrap();
        sales
            .to(CUSTOMER)
            .send(Message::text("first"))
            .await
            .unwrap();
        let limit = sales
            .to(CUSTOMER)
            .send(Message::text("second"))
            .await
            .unwrap_err();
        assert!(matches!(
            limit,
            Error::LocalRateLimited {
                retry_after_seconds: 60,
            }
        ));
        http.assert_sent_count(1);
    })
    .await;
}

#[laravel::test]
async fn encrypted_outbound_jobs_use_named_credentials_and_never_retry_an_ambiguous_response() {
    let app = application(false, 0);
    app.scope(async || {
        use laravel::db;
        db::transaction(async |tx| queue_tables::migrate(tx).await)
            .await
            .unwrap();
        let http = client::fake()
            .with(SUPPORT_URL, client::response().status(503))
            .prevent_stray_requests();
        let support = whatsapp().await.unwrap().connection("support").unwrap();
        let mut options = SendQueueOptions::default();
        options.queue = Some("outbound".into());
        options.delay = Some(Duration::from_secs(60));
        options.local_throttle_retries = 2;
        support
            .to(CUSTOMER)
            .queue_with(Message::text("private message"), options)
            .await
            .unwrap();
        http.assert_sent_count(0);

        let db = db::default_connection().unwrap();
        let payload: String = db
            .query("SELECT payload FROM jobs")
            .scalar()
            .await
            .unwrap()
            .unwrap();
        for secret in [SALES_TOKEN, SUPPORT_TOKEN, CUSTOMER, "private message"] {
            assert!(!payload.contains(secret));
        }
        app.command("queue:work messages --queue=outbound --stop-when-empty")
            .await
            .assert_successful();
        http.assert_sent_count(0);
        db.query("UPDATE jobs SET available_at = 0")
            .update()
            .await
            .unwrap();
        app.command("queue:work messages --queue=outbound --stop-when-empty")
            .await
            .assert_successful();
        app.command("queue:work messages --queue=outbound --stop-when-empty")
            .await
            .assert_successful();
        http.assert_sent_count(1);
        assert!(http.sent()[0].has_header("authorization", &format!("Bearer {SUPPORT_TOKEN}")));
        assert_eq!(
            db.query("SELECT COUNT(*) FROM failed_jobs")
                .scalar::<i64>()
                .await
                .unwrap(),
            Some(1)
        );
    })
    .await;
}

struct Customer(WhatsAppId);

impl Receives<WhatsAppChannel> for Customer {
    fn route(&self) -> Option<WhatsAppId> {
        Some(self.0.clone())
    }
}

struct OrderReady(WhatsAppNotification);

#[laravel::test]
async fn contact_names_survive_notifications_and_encrypted_jobs() {
    let app = application(false, 0);
    app.scope(async || {
        laravel::db::transaction(async |tx| queue_tables::migrate(tx).await)
            .await
            .unwrap();
        let http = client::fake()
            .with(SUPPORT_URL, json!({"messages":[{"id":WAMID}]}))
            .prevent_stray_requests();
        let support = whatsapp().await.unwrap().connection("support").unwrap();
        let customer = Customer(WhatsAppId::new(CUSTOMER).unwrap());
        let message = Message::contacts([whatsapp_for_laravel_rust::Contact::new("Pepe")]);
        let card = WhatsAppNotification::new(&support, message.clone()).unwrap();
        notification::to(&customer)
            .send(OrderReady(card.clone()))
            .await
            .unwrap();
        let mut options = SendQueueOptions::default();
        options.queue = Some("outbound".into());
        support
            .to(CUSTOMER)
            .queue_with(message, options.clone())
            .await
            .unwrap();
        card.queue_to(customer.0, options).await.unwrap();
        http.assert_sent_count(1);
        app.command("queue:work messages --queue=outbound --stop-when-empty")
            .await
            .assert_successful();
        http.assert_sent_count(3);
        for request in http.sent() {
            assert_eq!(
                request.data()["contacts"][0]["name"],
                json!({"formatted_name":"Pepe","first_name":"Pepe"})
            );
        }
    })
    .await;
}

#[laravel::notification]
impl OrderReady {
    #[via(WhatsAppChannel)]
    fn whatsapp(&self, _customer: &Customer) -> WhatsAppNotification {
        self.0.clone()
    }
}

#[laravel::test]
async fn native_notifications_route_templates_and_guard_the_frameworks_retrying_queue() {
    let app = application(false, 0);
    app.scope(async || {
        let support = whatsapp().await.unwrap().connection("support").unwrap();
        let message = WhatsAppNotification::new(
            &support,
            Message::template("order_ready", "en_US").body(["ORD-42"]),
        )
        .unwrap();
        let customer = Customer(WhatsAppId::new(CUSTOMER).unwrap());
        let http = client::fake()
            .with(SUPPORT_URL, json!({"messages":[{"id":WAMID}]}))
            .prevent_stray_requests();
        notification::to(&customer)
            .send(OrderReady(message.clone()))
            .await
            .unwrap();
        http.assert_sent_count(1);
        assert_eq!(http.sent()[0].data()["template"]["name"], "order_ready");

        let err = notification::to(&customer)
            .queue(OrderReady(message.clone()))
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("queue_to"));
        http.assert_sent_count(1);

        let fake = notification::fake();
        notification::to(&customer)
            .send(OrderReady(message))
            .await
            .unwrap();
        fake.assert_sent_to_where::<OrderReady>(&customer, |sent| {
            sent.message::<WhatsAppChannel>().is_some()
        });
        http.assert_sent_count(1);
    })
    .await;
}
