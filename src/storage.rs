use laravel::config::Config;
use laravel::config::database::{Database, Source};
use laravel::db::{self, AnyConnection, Driver};

use crate::Error;

pub(crate) fn validate_database(config: &Config, connection: Option<&str>) -> Result<(), Error> {
    let database = config.section::<Database>();
    let name = connection.unwrap_or(&database.default);
    let settings = database
        .connections
        .get(name)
        .ok_or(Error::InvalidConfiguration(
            "configure a Laravel database connection for WhatsApp persistence",
        ))?;
    let supported = match &settings.source {
        Source::Postgres(_) | Source::Sqlite(_) => true,
        Source::Url(url) => matches!(
            url.split_once(':').map(|(scheme, _)| scheme),
            Some("postgres" | "postgresql" | "sqlite")
        ),
        _ => false,
    };
    if !supported {
        return Err(Error::InvalidConfiguration(
            "WhatsApp persistence requires a PostgreSQL or SQLite Laravel database",
        ));
    }
    Ok(())
}

pub(crate) fn database(name: Option<&str>) -> Result<AnyConnection, Error> {
    let db = match name {
        Some(name) => db::connection(name),
        None => db::default_connection(),
    }
    .map_err(|_| Error::Persistence)?;
    if !matches!(db.driver(), Driver::Postgres | Driver::Sqlite) {
        return Err(Error::InvalidConfiguration(
            "WhatsApp persistence requires a PostgreSQL or SQLite Laravel database",
        ));
    }
    Ok(db.outside_transaction())
}
