use laravel::db::{self, Connection, Transaction};

use crate::{Error, MessageId, PhoneNumberId};

use super::{DeliveryObservation, DeliveryRecord, DeliveryStatus};

pub(super) struct Scope {
    pub(super) application: String,
    pub(super) connection: String,
    pub(super) phone: PhoneNumberId,
}

pub(super) struct Observation<'a> {
    pub(super) message_id: &'a MessageId,
    pub(super) key: &'a str,
    pub(super) status: DeliveryStatus,
    pub(super) occurred_at: i64,
    pub(super) error_code: Option<u32>,
    pub(super) correlation: Option<&'a str>,
}

#[derive(db::FromRow, Default)]
pub(super) struct StoredDelivery {
    id: i64,
    correlation_id: Option<String>,
    accepted_at: Option<i64>,
    sent_at: Option<i64>,
    delivered_at: Option<i64>,
    read_at: Option<i64>,
    failed_at: Option<i64>,
    unknown_at: Option<i64>,
    last_observed_at: i64,
}

impl StoredDelivery {
    fn update(&mut self, event: &Observation<'_>, observed_at: i64) {
        let milestone = match event.status {
            DeliveryStatus::Accepted => &mut self.accepted_at,
            DeliveryStatus::Sent => &mut self.sent_at,
            DeliveryStatus::Delivered => &mut self.delivered_at,
            DeliveryStatus::Read => &mut self.read_at,
            DeliveryStatus::Failed => &mut self.failed_at,
            DeliveryStatus::Unknown => &mut self.unknown_at,
        };
        *milestone = Some(milestone.map_or(event.occurred_at, |previous| {
            previous.min(event.occurred_at)
        }));
        self.last_observed_at = self.last_observed_at.max(observed_at);
        if self.correlation_id.is_none() && event.status == DeliveryStatus::Accepted {
            self.correlation_id = event.correlation.map(str::to_owned);
        }
    }

    fn status(&self) -> DeliveryStatus {
        if self.read_at.is_some() {
            DeliveryStatus::Read
        } else if self.delivered_at.is_some() {
            DeliveryStatus::Delivered
        } else if self.failed_at.is_some() {
            DeliveryStatus::Failed
        } else if self.sent_at.is_some() {
            DeliveryStatus::Sent
        } else if self.accepted_at.is_some() {
            DeliveryStatus::Accepted
        } else {
            DeliveryStatus::Unknown
        }
    }

    pub(super) fn into_public(
        self,
        message_id: MessageId,
        connection_name: String,
    ) -> DeliveryRecord {
        DeliveryRecord {
            message_id,
            connection_name,
            status: self.status(),
            accepted_at: self.accepted_at,
            sent_at: self.sent_at,
            delivered_at: self.delivered_at,
            read_at: self.read_at,
            failed_at: self.failed_at,
            unknown_at: self.unknown_at,
            last_observed_at: self.last_observed_at,
            correlation_id: self.correlation_id,
        }
    }
}

pub(super) async fn record(
    connection: &Connection,
    scope: &Scope,
    observed_at: i64,
    events: &[Observation<'_>],
) -> Result<(), Error> {
    connection
        .transaction_with_attempts(3, async |tx| {
            for event in events {
                record_one(tx, scope, observed_at, event).await?;
            }
            Ok(())
        })
        .await
        .map_err(|_| Error::Persistence)
}

async fn record_one(
    tx: &mut Transaction<'_>,
    scope: &Scope,
    observed_at: i64,
    event: &Observation<'_>,
) -> laravel::Result<()> {
    let phone = scope.phone.as_str();
    let message = event.message_id.as_str();

    // The upsert locks the same message for concurrent writers, including the first observation.
    let mut delivery = db::query!(
        tx,
        "INSERT INTO whatsapp_deliveries
             (application_scope, connection_name, phone_number_id, provider_message_id, last_observed_at)
         VALUES ({scope.application}, {scope.connection}, {phone}, {message}, {observed_at})
         ON CONFLICT (application_scope, connection_name, phone_number_id, provider_message_id)
         DO UPDATE SET last_observed_at = whatsapp_deliveries.last_observed_at
         RETURNING id, correlation_id, accepted_at, sent_at, delivered_at, read_at,
                   failed_at, unknown_at, last_observed_at"
    )
    .insert_returning_as::<StoredDelivery>()
    .await?
    .ok_or(Error::Persistence)?;

    let status = event.status.as_str();
    let error_code = event.error_code.map(i64::from);
    let inserted = db::query!(
        tx,
        "INSERT INTO whatsapp_delivery_observations
             (delivery_id, observation_key, status, occurred_at, observed_at, error_code)
         VALUES ({delivery.id}, {event.key}, {status}, {event.occurred_at}, {observed_at}, {error_code})
         ON CONFLICT (delivery_id, observation_key) DO NOTHING"
    )
    .insert()
    .await?
    .rows_affected();

    if inserted != 0 {
        delivery.update(event, observed_at);
        db::query!(
            tx,
            "UPDATE whatsapp_deliveries SET
                 correlation_id = {delivery.correlation_id}, accepted_at = {delivery.accepted_at},
                 sent_at = {delivery.sent_at}, delivered_at = {delivery.delivered_at},
                 read_at = {delivery.read_at}, failed_at = {delivery.failed_at},
                 unknown_at = {delivery.unknown_at}, last_observed_at = {delivery.last_observed_at}
             WHERE id = {delivery.id}"
        )
        .update()
        .await?;
    }
    Ok(())
}

pub(super) async fn find(
    connection: &Connection,
    scope: &Scope,
    message_id: &MessageId,
) -> Result<Option<StoredDelivery>, Error> {
    let phone = scope.phone.as_str();
    let message = message_id.as_str();
    db::query!(
        connection,
        "SELECT id, correlation_id, accepted_at, sent_at, delivered_at, read_at, failed_at,
                unknown_at, last_observed_at
         FROM whatsapp_deliveries
         WHERE application_scope = {scope.application} AND connection_name = {scope.connection}
           AND phone_number_id = {phone} AND provider_message_id = {message}"
    )
    .use_write_connection()
    .select_one_as::<StoredDelivery>()
    .await
    .map_err(|_| Error::Persistence)
}

#[derive(db::FromRow)]
struct StoredObservation {
    id: i64,
    status: String,
    occurred_at: i64,
    observed_at: i64,
    error_code: Option<i64>,
}

pub(super) async fn history(
    connection: &Connection,
    scope: &Scope,
    message_id: &MessageId,
    before: i64,
) -> Result<Vec<DeliveryObservation>, Error> {
    let phone = scope.phone.as_str();
    let message = message_id.as_str();
    let rows = db::query!(
        connection,
        "SELECT o.id, o.status, o.occurred_at, o.observed_at, o.error_code
         FROM whatsapp_deliveries d JOIN whatsapp_delivery_observations o ON o.delivery_id = d.id
         WHERE d.application_scope = {scope.application} AND d.connection_name = {scope.connection}
           AND d.phone_number_id = {phone} AND d.provider_message_id = {message} AND o.id < {before}
         ORDER BY o.id DESC LIMIT 100"
    )
    .use_write_connection()
    .select_as::<StoredObservation>()
    .await
    .map_err(|_| Error::Persistence)?;

    Ok(rows
        .into_iter()
        .map(|row| DeliveryObservation {
            id: row.id,
            status: DeliveryStatus::from_stored(&row.status),
            occurred_at: row.occurred_at,
            observed_at: row.observed_at,
            error_code: row.error_code.and_then(|code| u32::try_from(code).ok()),
        })
        .collect())
}

pub(super) async fn prune(
    connection: &Connection,
    scope: &str,
    cutoff: i64,
    apply: bool,
) -> Result<u64, Error> {
    // Count the delivery rows themselves. SQLite's delete count also includes rows removed
    // by the observation foreign key, which is not the number this command reports.
    let count = db::query!(
        connection,
        "SELECT COUNT(*) FROM (
             SELECT id FROM whatsapp_deliveries
             WHERE application_scope = {scope} AND last_observed_at <= {cutoff}
             ORDER BY last_observed_at, id LIMIT 100
         ) AS expired"
    )
    .use_write_connection()
    .scalar::<i64>()
    .await
    .map_err(|_| Error::Persistence)?
    .unwrap_or(0);
    if apply {
        db::query!(
            connection,
            "DELETE FROM whatsapp_deliveries
             WHERE application_scope = {scope} AND last_observed_at <= {cutoff}
               AND id IN (
                   SELECT id FROM whatsapp_deliveries
                   WHERE application_scope = {scope} AND last_observed_at <= {cutoff}
                   ORDER BY last_observed_at, id LIMIT 100
               )"
        )
        .delete()
        .await
        .map_err(|_| Error::Persistence)?;
    }
    u64::try_from(count).map_err(|_| Error::Persistence)
}
