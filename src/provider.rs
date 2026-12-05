use laravel::config::{Config, Env};
use laravel::container::{Container, Inject, Registrar};
use laravel::context::Context;
use laravel::foundation::ServiceProvider;

use crate::{Error, WhatsAppClient, WhatsAppConfig};

/// Registers WhatsApp configuration, its default client, and enabled webhook routes.
pub struct WhatsAppServiceProvider;

impl ServiceProvider for WhatsAppServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));
        app.singleton(async |container| {
            let config = container.config().section::<WhatsAppConfig>();
            Ok(WhatsAppClient::configured(config.connection()?)?)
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
        if !config.webhook_enabled || config.has_outbound_settings() {
            config.connection()?.validate()?;
        }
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
