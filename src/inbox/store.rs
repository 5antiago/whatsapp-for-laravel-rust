use laravel::db::{self, AssertSqlSafe, Connection, Driver, Query};

const INSERT_BATCH: usize = 128;
const PRUNE_BATCH: i64 = 500;
const SECONDS_PER_DAY: i64 = 86_400;

pub(super) struct Store {
    db: Connection,
    scope: String,
}

pub(super) struct NewEvent {
    pub key: String,
    pub connection: Option<String>,
    pub payload: String,
}

#[derive(db::FromRow)]
pub(super) struct Claim {
    pub id: i64,
    pub connection: Option<String>,
    pub payload: String,
    pub attempts: i64,
    pub lag_seconds: i64,
    generation: i64,
}

pub(super) enum Outcome {
    Processed,
    Retry {
        delay_seconds: u32,
        code: &'static str,
    },
    Failed {
        code: &'static str,
    },
}

#[derive(db::FromRow)]
pub(super) struct StateStats {
    pub state: String,
    pub count: i64,
    pub oldest_at: i64,
    pub oldest_age_seconds: i64,
    pub stale: i64,
}

#[derive(db::FromRow)]
pub(super) struct FailedEvent {
    pub id: i64,
    pub attempts: i64,
    pub failed_at: i64,
    pub code: Option<String>,
    pub has_payload: bool,
}

pub(super) struct PruneResult {
    pub payloads: i64,
    pub tombstones: i64,
}

#[derive(db::FromRow)]
struct Inserted {
    id: i64,
}

impl Store {
    pub(super) fn new(db: Connection, scope: String) -> Self {
        Self {
            db: db.outside_transaction(),
            scope,
        }
    }

    pub(super) async fn accept(&self, events: &[NewEvent]) -> laravel::Result<Vec<i64>> {
        if events.is_empty() {
            return Ok(Vec::new());
        }

        let scope = self.scope.as_str();
        let now: i64 = self
            .timed("SELECT DB_NOW")
            .use_write_connection()
            .scalar()
            .await
            .map_err(redact)?
            .ok_or_else(database_error)?;
        let mut ordered: Vec<_> = events.iter().collect();
        ordered.sort_by(|a, b| a.key.cmp(&b.key));
        let rows: Vec<_> = ordered
            .into_iter()
            .map(|event| Intake {
                scope,
                key: &event.key,
                connection: event.connection.as_deref(),
                payload: &event.payload,
                now,
            })
            .collect();

        self.db
            .transaction_with_attempts(3, async |tx| {
                let mut inserted = Vec::with_capacity(rows.len());
                for batch in rows.chunks(INSERT_BATCH) {
                    inserted.extend(
                        db::query!(
                            tx,
                            "INSERT INTO whatsapp_inbox
                                (scope, dedup_key, connection, payload, created_at, ready_at, dispatch_at)
                             VALUES {...batch(scope, key, connection, payload, now, now, now)}
                             ON CONFLICT (scope, dedup_key) DO NOTHING
                             RETURNING id"
                        )
                        .insert_returning_all_as::<Inserted>()
                        .await?
                        .into_iter()
                        .map(|row| row.id),
                    );
                }
                Ok(inserted)
            })
            .await
            .map_err(redact)
    }

    pub(super) async fn claim(
        &self,
        id: i64,
        lease_seconds: u32,
        max_attempts: u32,
    ) -> laravel::Result<Option<Claim>> {
        self.timed(
            "UPDATE whatsapp_inbox
             SET state = 'processing', generation = generation + 1, attempts = attempts + 1,
                 ready_at = DB_LIVE + $1, dispatch_at = DB_LIVE + $1
             WHERE scope = $2 AND id = $3 AND ready_at <= DB_NOW AND attempts < $4
                 AND state IN ('pending', 'retry', 'processing')
             RETURNING id, connection, payload, attempts, generation, DB_LIVE - created_at AS lag_seconds",
        )
        .bind(i64::from(lease_seconds))
        .bind(self.scope.as_str())
        .bind(id)
        .bind(i64::from(max_attempts))
        .update_returning_as()
        .await
        .map_err(redact)
    }

    pub(super) async fn finish(&self, claim: &Claim, result: Outcome) -> laravel::Result<bool> {
        let (state, delay, code) = match result {
            Outcome::Processed => ("processed", 0, None),
            Outcome::Retry {
                delay_seconds,
                code,
            } => ("retry", i64::from(delay_seconds), Some(code)),
            Outcome::Failed { code } => ("failed", 0, Some(code)),
        };

        self.timed(
            "UPDATE whatsapp_inbox
             SET state = CAST($1 AS TEXT), ready_at = DB_NOW + $2, dispatch_at = DB_NOW + $2,
                 terminal_at = CASE WHEN CAST($1 AS TEXT) IN ('processed', 'failed')
                                    THEN DB_NOW ELSE NULL END,
                 error_code = $3
             WHERE scope = $4 AND id = $5 AND generation = $6
                 AND state = 'processing' AND ready_at > DB_LIVE",
        )
        .bind(state)
        .bind(delay)
        .bind(code)
        .bind(self.scope.as_str())
        .bind(claim.id)
        .bind(claim.generation)
        .update()
        .await
        .map(|affected| affected == 1)
        .map_err(redact)
    }

    pub(super) async fn recover(
        &self,
        limit: i64,
        max_attempts: u32,
        dispatch_cooldown_seconds: u32,
        connection: Option<&str>,
    ) -> laravel::Result<(Vec<i64>, u64)> {
        let limit = limit.clamp(0, 1_000);
        let max_attempts = i64::from(max_attempts);
        let exhausted = self
            .timed(
                "UPDATE whatsapp_inbox
             SET state = 'failed', terminal_at = DB_NOW,
                 error_code = CASE WHEN state = 'processing' THEN 'lease_expired'
                                   ELSE 'attempts_exhausted' END
             WHERE scope = $1 AND state IN ('pending', 'retry', 'processing')
                 AND ready_at <= DB_NOW AND attempts >= $2
                 AND (CAST($3 AS TEXT) IS NULL OR connection = $3)
                 AND id IN (SELECT id FROM whatsapp_inbox
                            WHERE scope = $1 AND state IN ('pending', 'retry', 'processing')
                                AND ready_at <= DB_NOW AND attempts >= $2
                                AND (CAST($3 AS TEXT) IS NULL OR connection = $3)
                            ORDER BY ready_at, id LIMIT $4)",
            )
            .bind(self.scope.as_str())
            .bind(max_attempts)
            .bind(connection)
            .bind(limit)
            .update()
            .await
            .map_err(redact)?;

        self.timed(
            "UPDATE whatsapp_inbox
             SET dispatch_at = DB_NOW + $1
             WHERE scope = $2 AND state IN ('pending', 'retry', 'processing')
                 AND dispatch_at <= DB_NOW AND ready_at <= DB_NOW AND attempts < $3
                 AND (CAST($4 AS TEXT) IS NULL OR connection = $4)
                 AND id IN (SELECT id FROM whatsapp_inbox
                            WHERE scope = $2 AND state IN ('pending', 'retry', 'processing')
                                AND dispatch_at <= DB_NOW AND ready_at <= DB_NOW AND attempts < $3
                                AND (CAST($4 AS TEXT) IS NULL OR connection = $4)
                            ORDER BY dispatch_at, id LIMIT $5)
             RETURNING id",
        )
        .bind(i64::from(dispatch_cooldown_seconds))
        .bind(self.scope.as_str())
        .bind(max_attempts)
        .bind(connection)
        .bind(limit)
        .update_returning_all_as::<Inserted>()
        .await
        .map(|rows| (rows.into_iter().map(|row| row.id).collect(), exhausted))
        .map_err(redact)
    }

    pub(super) async fn stats(&self, connection: Option<&str>) -> laravel::Result<Vec<StateStats>> {
        self.timed(
            "SELECT state, COUNT(*) AS count, MIN(created_at) AS oldest_at,
                 DB_NOW - MIN(created_at) AS oldest_age_seconds,
                 COUNT(CASE WHEN state = 'processing' AND ready_at <= DB_NOW THEN 1 END) AS stale
             FROM whatsapp_inbox
             WHERE scope = $1 AND (CAST($2 AS TEXT) IS NULL OR connection = $2)
             GROUP BY state ORDER BY state",
        )
        .bind(self.scope.as_str())
        .bind(connection)
        .use_write_connection()
        .select_as()
        .await
        .map_err(redact)
    }

    pub(super) async fn failed(
        &self,
        connection: Option<&str>,
        after: i64,
        limit: i64,
    ) -> laravel::Result<Vec<FailedEvent>> {
        self.db
            .query(
                "SELECT id, attempts, terminal_at AS failed_at, error_code AS code,
                     payload IS NOT NULL AS has_payload
                 FROM whatsapp_inbox
                 WHERE scope = $1 AND state = 'failed' AND id > $2
                     AND (CAST($3 AS TEXT) IS NULL OR connection = $3)
                 ORDER BY id LIMIT $4",
            )
            .bind(self.scope.as_str())
            .bind(after)
            .bind(connection)
            .bind(limit.clamp(0, 1_000))
            .use_write_connection()
            .select_as()
            .await
            .map_err(redact)
    }

    pub(super) async fn retry(&self, id: i64, connection: Option<&str>) -> laravel::Result<bool> {
        self.timed(
            "UPDATE whatsapp_inbox
             SET state = 'pending', attempts = 0, ready_at = DB_NOW, dispatch_at = DB_NOW,
                 terminal_at = NULL, error_code = NULL
             WHERE scope = $1 AND id = $2 AND state = 'failed' AND payload IS NOT NULL
                 AND (CAST($3 AS TEXT) IS NULL OR connection = $3)",
        )
        .bind(self.scope.as_str())
        .bind(id)
        .bind(connection)
        .update()
        .await
        .map(|affected| affected == 1)
        .map_err(redact)
    }

    pub(super) async fn prune(
        &self,
        successful_days: u32,
        failed_days: u32,
        dedup_days: u32,
        connection: Option<&str>,
        apply: bool,
    ) -> laravel::Result<PruneResult> {
        let dedup_age = i64::from(dedup_days) * SECONDS_PER_DAY;
        let tombstones = self
            .prune_matching(
                Retention::Tombstone,
                dedup_age,
                dedup_age,
                connection,
                apply,
            )
            .await?;
        let payloads = self
            .prune_matching(
                Retention::Payload,
                i64::from(successful_days) * SECONDS_PER_DAY,
                i64::from(failed_days) * SECONDS_PER_DAY,
                connection,
                apply,
            )
            .await?;
        Ok(PruneResult {
            payloads,
            tombstones,
        })
    }

    async fn prune_matching(
        &self,
        retention: Retention,
        successful_age: i64,
        failed_age: i64,
        connection: Option<&str>,
        apply: bool,
    ) -> laravel::Result<i64> {
        let (payload_check, age_column) = match retention {
            Retention::Tombstone => ("payload IS NULL", "created_at"),
            Retention::Payload => ("payload IS NOT NULL", "terminal_at"),
        };
        let condition = format!(
            "scope = $1 AND (CAST($2 AS TEXT) IS NULL OR connection = $2)
             AND terminal_at IS NOT NULL AND {payload_check}
             AND ((state = 'processed' AND {age_column} <= DB_NOW - $3)
               OR (state = 'failed' AND {age_column} <= DB_NOW - $4))"
        );
        let ids = format!(
            "SELECT id FROM whatsapp_inbox WHERE {condition} ORDER BY terminal_at, id LIMIT $5"
        );
        let bind = |sql: &str| {
            self.timed(sql)
                .bind(self.scope.as_str())
                .bind(connection)
                .bind(successful_age)
                .bind(failed_age)
                .bind(PRUNE_BATCH)
        };
        if !apply {
            return bind(&format!("SELECT COUNT(*) FROM ({ids}) AS eligible"))
                .use_write_connection()
                .scalar()
                .await
                .map(|count| count.unwrap_or(0))
                .map_err(redact);
        }
        let predicate = format!("WHERE {condition} AND id IN ({ids})");
        let affected = match retention {
            Retention::Tombstone => {
                bind(&format!("DELETE FROM whatsapp_inbox {predicate}"))
                    .delete()
                    .await
            }
            Retention::Payload => {
                bind(&format!(
                    "UPDATE whatsapp_inbox SET payload = NULL {predicate}"
                ))
                .update()
                .await
            }
        }
        .map_err(redact)?;
        i64::try_from(affected).map_err(|_| database_error())
    }

    // `$n` must appear in ascending order. PostgreSQL binds it by number and SQLite by
    // appearance, so a later number written first would attach the wrong value on SQLite.
    fn timed(&self, sql: &str) -> Query<'static> {
        let (now, live) = match self.db.driver() {
            Driver::Postgres => (
                "CAST(FLOOR(EXTRACT(EPOCH FROM statement_timestamp())) AS BIGINT)",
                "CAST(FLOOR(EXTRACT(EPOCH FROM clock_timestamp())) AS BIGINT)",
            ),
            _ => ("unixepoch('now')", "unixepoch('now')"),
        };
        // The SQL and clock expressions are package constants. Runtime values are bound.
        self.db.query(AssertSqlSafe(
            sql.replace("DB_NOW", now).replace("DB_LIVE", live),
        ))
    }
}

enum Retention {
    Tombstone,
    Payload,
}

struct Intake<'a> {
    scope: &'a str,
    key: &'a str,
    connection: Option<&'a str>,
    payload: &'a str,
    now: i64,
}

fn redact(_: laravel::Error) -> laravel::Error {
    database_error()
}

fn database_error() -> laravel::Error {
    laravel::abort_with(503, "WhatsApp inbox database operation failed")
}
