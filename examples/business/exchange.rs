//! Single-process offline route example. Production needs an atomic shared claim store.
use laravel::{
    axum::extract::Request,
    container::{Inject, Registrar},
    foundation::ServiceProvider,
    http::Response,
};
use serde_json::json;
use std::{collections::HashSet, sync::Mutex};
use whatsapp_for_laravel_rust::flow_endpoint::{
    FlowAction, FlowEndpoint, FlowResponse, HandlerError,
};

pub struct FeedbackProvider;
struct Claims {
    seen: Mutex<HashSet<[u8; 32]>>,
}

impl ServiceProvider for FeedbackProvider {
    fn register(&self, app: &mut Registrar) {
        app.singleton(async |_| {
            let secret = std::env::var("FEEDBACK_APP_SECRET")?;
            let path = std::env::var("FEEDBACK_KEY_PATH")?;
            Ok(FlowEndpoint::new(secret, tokio::fs::read(path).await?)?)
        });
        app.singleton(async |_| {
            Ok(Claims {
                seen: Mutex::default(),
            })
        });
        app.routing().routes(|routes| {
            routes.post("/flows/feedback", exchange);
        });
    }
}

async fn exchange(
    endpoint: Inject<FlowEndpoint>,
    claims: Inject<Claims>,
    request: Request,
) -> Response {
    endpoint
        .respond(
            request,
            |id| async move {
                let mut seen = claims.seen.lock().map_err(|_| HandlerError)?;
                if seen.len() >= 1000 {
                    return Err(HandlerError);
                }
                Ok(seen.insert(id))
            },
            |input| async move {
                match input.action {
                    FlowAction::Init | FlowAction::Back => {
                        FlowResponse::screen("FEEDBACK", json!({}))
                    }
                    FlowAction::DataExchange if input.screen.as_deref() == Some("FEEDBACK") => {
                        FlowResponse::screen("FEEDBACK", json!({}))
                    }
                    _ => Err(HandlerError),
                }
            },
        )
        .await
}
