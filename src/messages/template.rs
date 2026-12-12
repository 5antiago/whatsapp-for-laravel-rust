use std::collections::HashSet;

use super::{MediaSource, ProductSection};
use crate::ProductRetailerId;
use crate::{Error, PhoneNumberId};
use serde::Serialize;
use serde_json::Value;

/// An approved template with typed header, body, and dynamic button components.
#[derive(Clone, Serialize)]
pub struct TemplateMessage {
    name: String,
    language: Language,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    components: Vec<Component>,
}

#[derive(Clone, Serialize)]
struct Language {
    code: String,
}

impl TemplateMessage {
    pub(crate) fn new(name: String, code: String) -> Self {
        Self {
            name,
            language: Language { code },
            components: Vec::new(),
        }
    }

    /// Returns the approved template's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the template's language code.
    pub fn language(&self) -> &str {
        &self.language.code
    }

    /// Sets the positional body variables to the given text values, in template order.
    pub fn body(self, parameters: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.body_parameters(parameters.into_iter().map(TemplateParameter::text))
    }

    /// Sets an explicit list of body variables, including named text or typed values.
    pub fn body_parameters(
        mut self,
        parameters: impl IntoIterator<Item = TemplateParameter>,
    ) -> Self {
        self.components
            .retain(|component| !matches!(component, Component::Body { .. }));
        let parameters: Vec<_> = parameters.into_iter().collect();
        if !parameters.is_empty() {
            self.components.push(Component::Body { parameters });
        }
        self
    }

    /// Sets the single dynamic header variable, such as text or an uploaded image.
    pub fn header(mut self, parameter: TemplateParameter) -> Self {
        self.components
            .retain(|component| !matches!(component, Component::Header { .. }));
        self.components.push(Component::Header {
            parameters: [parameter],
        });
        self
    }

    /// Sets a dynamic button parameter at the template's zero-based button index.
    pub fn button(mut self, index: u8, parameter: ButtonParameter) -> Self {
        self.components.retain(|component| {
            !matches!(component, Component::Button { index: previous, .. } if previous.number() == index)
        });
        let (sub_type, parameter) = match parameter {
            ButtonParameter::Catalog(thumbnail_product_retailer_id) => (
                ButtonKind::Catalog,
                ButtonValue::Action {
                    action: Action::Catalog {
                        thumbnail_product_retailer_id,
                    },
                },
            ),
            ButtonParameter::Products {
                thumbnail_product_retailer_id,
                sections,
            } => (
                ButtonKind::Mpm,
                ButtonValue::Action {
                    action: Action::Products {
                        thumbnail_product_retailer_id,
                        sections,
                    },
                },
            ),
            ButtonParameter::Flow {
                flow_token,
                flow_action_data,
            } => (
                ButtonKind::Flow,
                ButtonValue::Action {
                    action: Action::Flow {
                        flow_token,
                        flow_action_data,
                    },
                },
            ),
            ButtonParameter::Url(text) => (ButtonKind::Url, ButtonValue::Text { text }),
            ButtonParameter::QuickReply(payload) => {
                (ButtonKind::QuickReply, ButtonValue::Payload { payload })
            }
            ButtonParameter::CopyCode(coupon_code) => (
                ButtonKind::CopyCode,
                ButtonValue::CouponCode { coupon_code },
            ),
        };
        self.components.push(Component::Button {
            index: if matches!(sub_type, ButtonKind::Catalog | ButtonKind::Mpm) {
                ButtonIndex::Number(index)
            } else {
                ButtonIndex::Text(index)
            },
            sub_type,
            parameters: [parameter],
        });
        self
    }

    pub(crate) fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        if !valid_name(&self.name) || self.name.len() > 512 {
            return Err(Error::InvalidMessage(
                "template name must use lowercase letters, digits, or underscores (up to 512 characters)",
            ));
        }
        let code = &self.language.code;
        if code.is_empty()
            || code.len() > 16
            || !code
                .split('_')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphabetic()))
        {
            return Err(Error::InvalidMessage("invalid template language code"));
        }

        let mut named = false;
        let mut positional = false;
        for component in &self.components {
            let parameters = match component {
                Component::Header { parameters } => {
                    if matches!(
                        parameters[0],
                        TemplateParameter::Currency { .. } | TemplateParameter::DateTime { .. }
                    ) {
                        return Err(Error::InvalidMessage(
                            "template headers support text or media",
                        ));
                    }
                    parameters.as_slice()
                }
                Component::Body { parameters } => {
                    if parameters.iter().any(TemplateParameter::is_media) {
                        return Err(Error::InvalidMessage(
                            "template media is only supported in headers",
                        ));
                    }
                    parameters.as_slice()
                }
                Component::Button {
                    index, parameters, ..
                } => {
                    if index.number() > 9 {
                        return Err(Error::InvalidMessage(
                            "template button parameters require a nonempty value and an index from 0 to 9",
                        ));
                    }
                    parameters[0].validate(index.number())?;
                    continue;
                }
            };

            let mut names = HashSet::new();
            for parameter in parameters {
                parameter.validate(phone)?;
                if let TemplateParameter::Text {
                    parameter_name: Some(name),
                    ..
                } = parameter
                {
                    named = true;
                    if !names.insert(name) {
                        return Err(Error::InvalidMessage(
                            "named parameters must be unique per component",
                        ));
                    }
                } else if !parameter.is_media() {
                    positional = true;
                }
            }
        }
        if named && positional {
            return Err(Error::InvalidMessage(
                "template parameters must use one variable format",
            ));
        }
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Component {
    Header {
        parameters: [TemplateParameter; 1],
    },
    Body {
        parameters: Vec<TemplateParameter>,
    },
    Button {
        index: ButtonIndex,
        sub_type: ButtonKind,
        parameters: [ButtonValue; 1],
    },
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
enum ButtonIndex {
    Number(u8),
    Text(#[serde(serialize_with = "index_text")] u8),
}

impl ButtonIndex {
    fn number(&self) -> u8 {
        match *self {
            Self::Number(i) | Self::Text(i) => i,
        }
    }
}

fn index_text<S: serde::Serializer>(value: &u8, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

/// Dynamic template parameter values for header and body components.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum TemplateParameter {
    /// Positional or named text.
    Text {
        /// Text value for the placeholder.
        text: String,
        /// The placeholder name for an approved named template.
        #[serde(skip_serializing_if = "Option::is_none")]
        parameter_name: Option<String>,
    },
    /// A positional currency value.
    Currency {
        /// Currency formatting inputs.
        currency: Currency,
    },
    /// A positional date-time value.
    DateTime {
        /// Fallback text rendered for the date-time placeholder.
        date_time: DateTime,
    },
    /// An image header by media ID or URL.
    Image {
        /// Image source.
        image: MediaSource,
    },
    /// A video header by media ID or URL.
    Video {
        /// Video source.
        video: MediaSource,
    },
    /// A document header by media ID or URL.
    Document {
        /// Document source.
        document: MediaSource,
    },
}

/// Currency data for an approved template parameter.
#[derive(Clone, Serialize)]
pub struct Currency {
    fallback_value: String,
    code: String,
    amount_1000: i64,
}

/// Date-time data for an approved template parameter.
#[derive(Clone, Serialize)]
pub struct DateTime {
    fallback_value: String,
}

impl TemplateParameter {
    /// Creates a positional text parameter.
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text {
            text: text.into(),
            parameter_name: None,
        }
    }

    /// Creates a named text parameter without the surrounding braces.
    pub fn named_text(name: impl Into<String>, text: impl Into<String>) -> Self {
        Self::Text {
            text: text.into(),
            parameter_name: Some(name.into()),
        }
    }

    /// Creates a currency parameter with a three-letter ISO currency code and an amount in thousandths.
    pub fn currency(
        fallback: impl Into<String>,
        code: impl Into<String>,
        amount_1000: i64,
    ) -> Self {
        Self::Currency {
            currency: Currency {
                fallback_value: fallback.into(),
                code: code.into(),
                amount_1000,
            },
        }
    }

    /// Creates a date-time parameter with the displayed fallback value.
    pub fn date_time(fallback: impl Into<String>) -> Self {
        Self::DateTime {
            date_time: DateTime {
                fallback_value: fallback.into(),
            },
        }
    }

    fn is_media(&self) -> bool {
        matches!(
            self,
            Self::Image { .. } | Self::Video { .. } | Self::Document { .. }
        )
    }

    fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        match self {
            Self::Text {
                text,
                parameter_name,
            } => {
                if text.trim().is_empty()
                    || parameter_name.as_ref().is_some_and(|name| {
                        name.is_empty()
                            || !name
                                .bytes()
                                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
                    })
                {
                    return Err(Error::InvalidMessage("invalid template text parameter"));
                }
            }
            Self::Currency { currency } => {
                if currency.fallback_value.trim().is_empty()
                    || currency.code.len() != 3
                    || !currency.code.bytes().all(|byte| byte.is_ascii_uppercase())
                {
                    return Err(Error::InvalidMessage(
                        "currency requires fallback text and an ISO currency code",
                    ));
                }
            }
            Self::DateTime { date_time } => {
                if date_time.fallback_value.trim().is_empty() {
                    return Err(Error::InvalidMessage("date-time requires fallback text"));
                }
            }
            Self::Image { image }
            | Self::Video { video: image }
            | Self::Document { document: image } => {
                image.validate(phone)?;
            }
        }
        Ok(())
    }
}

/// Dynamic values for approved template buttons.
#[derive(Clone)]
#[non_exhaustive]
pub enum ButtonParameter {
    /// The variable suffix of a dynamic URL button.
    Url(String),
    /// The developer-defined quick reply payload.
    QuickReply(String),
    /// A coupon code for a copy-code button.
    CopyCode(String),
    /// Thumbnail for a catalog template at index zero.
    Catalog(ProductRetailerId),
    /// Multi-product template button at index zero.
    Products {
        /// Product used for the thumbnail.
        thumbnail_product_retailer_id: ProductRetailerId,
        /// Sections from the connected catalog.
        sections: Vec<ProductSection>,
    },
    /// Approved Flow button.
    Flow {
        /// Opaque correlation token without credentials or personal data.
        flow_token: String,
        /// Optional initial data for navigation.
        flow_action_data: Option<Value>,
    },
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "snake_case")]
enum ButtonKind {
    Url,
    QuickReply,
    CopyCode,
    #[serde(rename = "CATALOG")]
    Catalog,
    Mpm,
    Flow,
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ButtonValue {
    Text { text: String },
    Payload { payload: String },
    CouponCode { coupon_code: String },
    Action { action: Action },
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
enum Action {
    Catalog {
        thumbnail_product_retailer_id: ProductRetailerId,
    },
    Products {
        thumbnail_product_retailer_id: ProductRetailerId,
        sections: Vec<ProductSection>,
    },
    Flow {
        flow_token: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        flow_action_data: Option<Value>,
    },
}

impl ButtonValue {
    fn validate(&self, index: u8) -> Result<(), Error> {
        let value = match self {
            Self::Text { text } => text,
            Self::Payload { payload } => payload,
            Self::CouponCode { coupon_code } => coupon_code,
            Self::Action {
                action:
                    Action::Flow {
                        flow_token,
                        flow_action_data,
                    },
            } => {
                if flow_action_data
                    .as_ref()
                    .is_some_and(|v| !matches!(v,Value::Object(map) if !map.is_empty()))
                {
                    return Err(Error::InvalidMessage(
                        "Flow action data must be a nonempty object",
                    ));
                }
                flow_token
            }
            Self::Action { .. } if index != 0 => {
                return Err(Error::InvalidMessage(
                    "commerce templates require button index zero",
                ));
            }
            Self::Action {
                action: Action::Products { sections, .. },
            } => return ProductSection::validate_all(sections),
            Self::Action {
                action: Action::Catalog { .. },
            } => return Ok(()),
        };
        if value.trim().is_empty() {
            return Err(Error::InvalidMessage(
                "template button parameters require a nonempty value",
            ));
        }
        Ok(())
    }
}
