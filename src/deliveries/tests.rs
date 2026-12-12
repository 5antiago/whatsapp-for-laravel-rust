use laravel::Application;
use laravel::config::Env;
use laravel::config::database::ConnectionConfig as DatabaseConnection;
use laravel::testing::MakesConsoleRequests;
use serde_json::json;

use crate::{
    ConnectionConfig, MessageId, SendResponse, WhatsAppConnectionsConfig,
    WhatsAppReliabilityConfig, WhatsAppServiceProvider, whatsapp,
};

use super::persistence::{self, Observation};
use super::{DeliveryStatus, DeliveryTracker};

fn application() -> Application {
    with_database("sqlite::memory:".to_owned())
}

fn with_database(url: String) -> Application {
    let sqlite = url.starts_with("sqlite:");
    Application::configure()
        .replace_env(Env::from_iter([
            ("APP_ENV", "testing"),
            ("CACHE_STORE", "memory"),
        ]))
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_config(move |config, _| {
            let mut database = DatabaseConnection::new(url.clone());
            database.max_connections = if sqlite { 1 } else { 8 };
            database.idle_timeout = None;
            database.max_lifetime = None;
            config.database.default = "delivery-test".into();
            config.database.add_connection("delivery-test", database);

            let mut settings = WhatsAppReliabilityConfig::default();
            settings.application_scope = Some("delivery-tests".into());
            settings.delivery_tracking = true;
            config.set(settings);
            config.set(
                WhatsAppConnectionsConfig::new()
                    .with_default("sales")
                    .with_connection(
                        "sales",
                        ConnectionConfig::new("sample-token", "101", "v27.0"),
                    )
                    .with_connection(
                        "support",
                        ConnectionConfig::new("sample-token-2", "102", "v27.0"),
                    ),
            );
        })
        .create()
}

#[laravel::test]
async fn records_distinct_delivery_evidence_and_prunes_only_the_matching_scope() {
    let app = application();
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        let client = whatsapp().await.unwrap();
        let tracker = DeliveryTracker::new(&client).unwrap();
        let message_id = MessageId::new("wamid.delivery-test").unwrap();
        let observation = |key, status, occurred_at, error_code| Observation {
            message_id: &message_id,
            key,
            status,
            occurred_at,
            error_code,
            correlation: None,
        };
        let events = [
            observation("read:30", DeliveryStatus::Read, 30, None),
            observation("failed:34", DeliveryStatus::Failed, 34, Some(131026)),
            observation("sent:20", DeliveryStatus::Sent, 20, None),
            observation("delivered:25", DeliveryStatus::Delivered, 25, None),
            observation("unknown:35", DeliveryStatus::Unknown, 35, None),
        ];
        for (index, event) in events.iter().enumerate() {
            let observed_at = 100 + index as i64;
            persistence::record(
                &tracker.connection,
                &tracker.scope,
                observed_at,
                std::slice::from_ref(event),
            )
            .await
            .unwrap();
        }
        persistence::record(&tracker.connection, &tracker.scope, 200, &events)
            .await
            .unwrap();

        let record = tracker.find(&message_id).await.unwrap().unwrap();
        assert_eq!(record.status, DeliveryStatus::Read);
        assert_eq!(record.last_observed_at, 104);
        assert_eq!(record.accepted_at, None);
        assert_eq!(record.sent_at, Some(20));
        assert_eq!(record.delivered_at, Some(25));
        assert_eq!(record.failed_at, Some(34));
        assert_eq!(record.unknown_at, Some(35));

        let response: SendResponse = serde_json::from_value(json!({
            "messages": [{"id": message_id.as_str()}]
        }))
        .unwrap();
        tracker
            .accepted(&response, Some("test-correlation"))
            .await
            .unwrap();
        let record = tracker.find(&message_id).await.unwrap().unwrap();
        assert_eq!(record.status, DeliveryStatus::Read);
        assert!(record.accepted_at.is_some());
        assert_eq!(record.correlation_id.as_deref(), Some("test-correlation"));
        assert_eq!(record.estimated_delivery_seconds(), None);

        let history = tracker.history(&message_id).await.unwrap();
        assert_eq!(history.len(), 6);
        assert_eq!(history[0].status, DeliveryStatus::Accepted);
        assert_eq!(
            history
                .iter()
                .find(|event| event.status == DeliveryStatus::Failed)
                .unwrap()
                .error_code,
            Some(131026)
        );
        assert_eq!(
            tracker
                .history_before(&message_id, history[0].id)
                .await
                .unwrap()
                .len(),
            5
        );

        let support = DeliveryTracker::new(&client.connection("support").unwrap()).unwrap();
        assert!(support.find(&message_id).await.unwrap().is_none());
        assert!(support.history(&message_id).await.unwrap().is_empty());

        assert_eq!(
            persistence::prune(&tracker.connection, "another-app", i64::MAX, true)
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            persistence::prune(&tracker.connection, "delivery-tests", i64::MAX, false)
                .await
                .unwrap(),
            1
        );
        assert!(tracker.find(&message_id).await.unwrap().is_some());
        assert_eq!(
            persistence::prune(&tracker.connection, "delivery-tests", i64::MAX, true)
                .await
                .unwrap(),
            1
        );
        assert!(tracker.find(&message_id).await.unwrap().is_none());
        assert!(tracker.history(&message_id).await.unwrap().is_empty());
    })
    .await;
}

#[laravel::test]
#[ignore = "requires WHATSAPP_TEST_POSTGRES_URL pointing to a disposable empty database"]
async fn postgres_projects_concurrent_delivery_statuses_transactionally() {
    let url = std::env::var("WHATSAPP_TEST_POSTGRES_URL").expect("PostgreSQL integration test URL");
    let app = with_database(url);
    app.command("migrate --force").await.assert_successful();
    app.scope(async || {
        let tracker = whatsapp().await.unwrap().deliveries().unwrap();
        let id = MessageId::new("wamid.concurrent-postgres-delivery").unwrap();
        let observations = [
            Observation {
                message_id: &id,
                key: "read:30",
                status: DeliveryStatus::Read,
                occurred_at: 30,
                error_code: None,
                correlation: None,
            },
            Observation {
                message_id: &id,
                key: "sent:20",
                status: DeliveryStatus::Sent,
                occurred_at: 20,
                error_code: None,
                correlation: None,
            },
            Observation {
                message_id: &id,
                key: "failed:40",
                status: DeliveryStatus::Failed,
                occurred_at: 40,
                error_code: Some(131026),
                correlation: None,
            },
        ];
        let recording = |event| {
            persistence::record(
                &tracker.connection,
                &tracker.scope,
                50,
                std::slice::from_ref(event),
            )
        };
        let (read, sent, failed, duplicate) = laravel::task::join!(
            recording(&observations[0]),
            recording(&observations[1]),
            recording(&observations[2]),
            recording(&observations[0]),
        );
        for result in [read, sent, failed, duplicate] {
            result.unwrap();
        }
        let status = tracker.find(&id).await.unwrap().unwrap();
        assert_eq!(status.status, DeliveryStatus::Read);
        assert_eq!(status.read_at, Some(30));
        assert_eq!(status.sent_at, Some(20));
        assert_eq!(status.failed_at, Some(40));
        assert_eq!(tracker.history(&id).await.unwrap().len(), 3);
    })
    .await;
}
