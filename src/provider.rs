use laravel::config::{Config, Env};
use laravel::container::{Container, Inject, Registrar};
use laravel::context::Context;
use laravel::foundation::ServiceProvider;

use crate::{
    Error, WhatsAppClient, WhatsAppConfig, WhatsAppConnections, WhatsAppConnectionsConfig,
};

/// Registers WhatsApp configuration, its connections, and enabled webhook routes.
pub struct WhatsAppServiceProvider;

impl ServiceProvider for WhatsAppServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        config.set(WhatsAppConnectionsConfig::default());
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));
        #[cfg(any(feature = "durable-inbox", feature = "delivery-tracking"))]
        let reliability = app
            .config()
            .section::<crate::WhatsAppReliabilityConfig>()
            .clone();
        #[cfg(feature = "durable-inbox")]
        crate::inbox::register(app, &reliability);
        #[cfg(feature = "delivery-tracking")]
        crate::deliveries::register(app, &reliability);
        app.singleton(async |container| {
            let config = container.config();
            Ok(WhatsAppConnections::build(
                config.section::<WhatsAppConfig>(),
                config.section::<WhatsAppConnectionsConfig>(),
            )?)
        });
        app.singleton(async |container| {
            let connections = container.resolve::<WhatsAppConnections>().await?;
            Ok(connections.default_connection()?)
        });

        #[cfg(feature = "webhooks")]
        {
            let config = app.config().section::<WhatsAppConfig>();
            if config.webhook_enabled && config.validate_webhook().is_ok() {
                let path = config.webhook_path.clone();
                app.routing().routes(move |routes| {
                    routes.get(&path, crate::webhooks::verify);
                    routes.post(&path, crate::webhooks::receive);
                });
            }
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let config = app.config().section::<WhatsAppConfig>();
        config.validate_webhook()?;
        app.config()
            .section::<crate::WhatsAppReliabilityConfig>()
            .validate(app.config(), config)?;
        app.resolve::<WhatsAppConnections>().await?;
        Ok(())
    }
}

/// Resolves the default WhatsApp client in the current Laravel application.
///
/// This can be used from a Laravel handler, listener, or `Application::scope`.
/// For use outside Laravel, construct a `WhatsAppClient` from explicit credentials.
pub async fn whatsapp() -> laravel::Result<Inject<WhatsAppClient>> {
    if Context::current().is_none() {
        return Err(Error::ApplicationScope.into());
    }
    laravel::resolve::<WhatsAppClient>().await
}

/// Resolves the configured WhatsApp connections in the current Laravel application.
///
/// Use this for named or phone-based selection, including apps with inbound webhooks
/// enabled and no outbound configuration.
pub async fn whatsapp_connections() -> laravel::Result<Inject<WhatsAppConnections>> {
    if Context::current().is_none() {
        return Err(Error::ApplicationScope.into());
    }
    laravel::resolve::<WhatsAppConnections>().await
}
