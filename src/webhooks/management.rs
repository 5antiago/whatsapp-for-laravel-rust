use super::WebhookEvent;
use crate::events::{
    AccountUpdated, BusinessCapabilityUpdated, FlowUpdated, PhoneNumberQualityUpdated,
    TemplateCategoryUpdated, TemplateComponentsUpdated, TemplateQualityUpdated,
    TemplateStatusUpdated,
};
use crate::{BusinessAccountId, TemplateId};
use serde_json::Value;

pub(super) fn decode(
    account: &BusinessAccountId,
    time: Option<u64>,
    field: &str,
    raw: &Value,
) -> Option<WebhookEvent> {
    let value = raw.get("value")?.as_object()?;
    let text = |key: &str| value.get(key)?.as_str().map(str::to_owned);
    let limit = |key: &str| value.get(key)?.as_u64();
    let template = || {
        let id = value.get("message_template_id")?;
        let mut template = match id {
            Value::String(id) => TemplateId::new(id.as_str()).ok(),
            _ => TemplateId::new(id.as_u64()?.to_string()).ok(),
        }?;
        template.bind(account);
        Some(template)
    };
    let business_account_id = account.clone();
    Some(match field {
        "message_template_status_update" => {
            WebhookEvent::TemplateStatusUpdated(TemplateStatusUpdated {
                business_account_id,
                time,
                template_id: template()?,
                status: text("event")?,
                reason: text("reason"),
                name: text("message_template_name"),
                language: text("message_template_language"),
                raw: raw.clone(),
            })
        }
        "message_template_quality_update" => {
            WebhookEvent::TemplateQualityUpdated(TemplateQualityUpdated {
                business_account_id,
                time,
                template_id: template()?,
                previous_quality_score: text("previous_quality_score"),
                new_quality_score: text("new_quality_score")?,
                raw: raw.clone(),
            })
        }
        "template_category_update" => {
            WebhookEvent::TemplateCategoryUpdated(TemplateCategoryUpdated {
                business_account_id,
                time,
                template_id: template()?,
                previous_category: text("previous_category"),
                new_category: text("new_category")?,
                correct_category: text("correct_category"),
                raw: raw.clone(),
            })
        }
        "message_template_components_update" => {
            WebhookEvent::TemplateComponentsUpdated(TemplateComponentsUpdated {
                business_account_id,
                time,
                template_id: template()?,
                body: text("message_template_element"),
                raw: raw.clone(),
            })
        }
        "account_update" => WebhookEvent::AccountUpdated(AccountUpdated {
            business_account_id,
            time,
            event: text("event")?,
            raw: raw.clone(),
        }),
        "business_capability_update" => {
            WebhookEvent::BusinessCapabilityUpdated(BusinessCapabilityUpdated {
                business_account_id,
                time,
                max_daily_conversations_per_business: limit("max_daily_conversations_per_business"),
                max_phone_numbers_per_business: limit("max_phone_numbers_per_business"),
                max_phone_numbers_per_waba: limit("max_phone_numbers_per_waba"),
                raw: raw.clone(),
            })
        }
        "phone_number_quality_update" => {
            WebhookEvent::PhoneNumberQualityUpdated(PhoneNumberQualityUpdated {
                business_account_id,
                time,
                event: text("event")?,
                display_phone_number: text("display_phone_number")?,
                current_limit: text("current_limit"),
                raw: raw.clone(),
            })
        }
        "flows" => WebhookEvent::FlowUpdated(FlowUpdated {
            business_account_id,
            time,
            flow_id: {
                let mut id = crate::FlowId::new(text("flow_id")?).ok()?;
                id.bind(account);
                id
            },
            event: text("event")?,
            old_status: text("old_status"),
            new_status: text("new_status"),
            alert_state: text("alert_state"),
            raw: raw.clone(),
        }),
        _ => return None,
    })
}
