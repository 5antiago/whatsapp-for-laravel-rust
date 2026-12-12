use super::{
    ButtonHeader, InteractiveKind, InteractiveMessage, ListHeader, Text, validate_footer,
    validate_header, validate_text,
};
use crate::{CatalogId, Error, FlowId, Message, PhoneNumberId, ProductRetailerId};
use serde::Serialize;
use serde_json::Value;

/// A single catalog item. A body and footer are optional.
#[derive(Clone, Serialize)]
pub struct ProductMessage {
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    footer: Option<Text>,
    action: ProductItemAction,
}

#[derive(Clone, Serialize)]
struct ProductItemAction {
    catalog_id: CatalogId,
    product_retailer_id: ProductRetailerId,
}

/// A collection of products grouped by section.
#[derive(Clone, Serialize)]
pub struct ProductListMessage {
    header: ListHeader,
    body: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    footer: Option<Text>,
    action: ProductsAction,
}

#[derive(Clone, Serialize)]
struct ProductsAction {
    catalog_id: CatalogId,
    sections: Vec<ProductSection>,
}

/// A titled section in a product list or multi-product template.
#[derive(Clone, Serialize)]
pub struct ProductSection {
    title: String,
    product_items: Vec<ProductItem>,
}

#[derive(Clone, Serialize)]
struct ProductItem {
    product_retailer_id: ProductRetailerId,
}

impl ProductSection {
    /// Creates a section with a title of up to 24 characters.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            product_items: Vec::new(),
        }
    }

    /// Adds one item from the selected catalog.
    pub fn product(mut self, product_retailer_id: ProductRetailerId) -> Self {
        self.product_items.push(ProductItem {
            product_retailer_id,
        });
        self
    }

    pub(in crate::messages) fn validate_all(sections: &[Self]) -> Result<(), Error> {
        if !(1..=10).contains(&sections.len())
            || sections
                .iter()
                .map(|s| s.product_items.len())
                .sum::<usize>()
                > 30
        {
            return Err(Error::InvalidMessage(
                "provide 1 to 10 sections and at most 30 products in total",
            ));
        }
        for section in sections {
            validate_text(
                &section.title,
                24,
                "section titles must contain 1 to 24 characters",
            )?;
            if section.product_items.is_empty() {
                return Err(Error::InvalidMessage("each section requires a product"));
            }
        }
        Ok(())
    }
}

/// A link to the connected catalog with a product thumbnail.
#[derive(Clone, Serialize)]
pub struct CatalogMessage {
    body: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    footer: Option<Text>,
    action: CatalogAction,
}

#[derive(Clone, Serialize)]
struct CatalogAction {
    name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    parameters: Option<Thumbnail>,
}

#[derive(Clone, Serialize)]
struct Thumbnail {
    thumbnail_product_retailer_id: ProductRetailerId,
}

impl Message {
    /// Promotes one product without a catalog lookup.
    pub fn product(
        catalog_id: CatalogId,
        product_retailer_id: ProductRetailerId,
    ) -> ProductMessage {
        ProductMessage {
            body: None,
            footer: None,
            action: ProductItemAction {
                catalog_id,
                product_retailer_id,
            },
        }
    }

    /// Starts a product list. Supply a text header, body and at least one section.
    pub fn products(catalog_id: CatalogId) -> ProductListMessage {
        ProductListMessage {
            header: ListHeader {
                kind: "text",
                text: String::new(),
            },
            body: Text {
                text: String::new(),
            },
            footer: None,
            action: ProductsAction {
                catalog_id,
                sections: Vec::new(),
            },
        }
    }

    /// Opens the connected catalog with its default thumbnail.
    pub fn catalog(body: impl Into<String>) -> CatalogMessage {
        CatalogMessage {
            body: Text { text: body.into() },
            footer: None,
            action: CatalogAction {
                name: "catalog_message",
                parameters: None,
            },
        }
    }

    /// Opens a WhatsApp Flow by ID. Set the body and call to action before sending.
    pub fn flow(flow_id: FlowId) -> FlowMessage {
        FlowMessage::new(FlowTarget::Id { flow_id })
    }

    /// Opens a WhatsApp Flow by its current name.
    pub fn flow_named(name: impl Into<String>) -> FlowMessage {
        FlowMessage::new(FlowTarget::Name {
            flow_name: name.into(),
        })
    }
}

impl ProductMessage {
    /// Sets optional body text.
    pub fn body(mut self, text: impl Into<String>) -> Self {
        self.body = Some(Text { text: text.into() });
        self
    }

    pub(super) fn validate(&self, account: Option<&crate::BusinessAccountId>) -> Result<(), Error> {
        self.action.catalog_id.check_account(account)?;
        if let Some(body) = &self.body {
            validate_body(body)?;
        }
        validate_footer(self.footer.as_ref())
    }
}

impl ProductListMessage {
    /// Sets the required text header.
    pub fn header(mut self, text: impl Into<String>) -> Self {
        self.header.text = text.into();
        self
    }

    /// Sets the required body.
    pub fn body(mut self, text: impl Into<String>) -> Self {
        self.body.text = text.into();
        self
    }

    /// Appends a section to this list.
    pub fn section(mut self, section: ProductSection) -> Self {
        self.action.sections.push(section);
        self
    }

    pub(super) fn validate(&self, account: Option<&crate::BusinessAccountId>) -> Result<(), Error> {
        self.action.catalog_id.check_account(account)?;
        validate_header(&self.header.text)?;
        validate_body(&self.body)?;
        validate_footer(self.footer.as_ref())?;
        ProductSection::validate_all(&self.action.sections)
    }
}

impl CatalogMessage {
    /// Selects an item to use for the thumbnail.
    pub fn thumbnail(mut self, thumbnail_product_retailer_id: ProductRetailerId) -> Self {
        self.action.parameters = Some(Thumbnail {
            thumbnail_product_retailer_id,
        });
        self
    }

    pub(super) fn validate(&self) -> Result<(), Error> {
        validate_body(&self.body)?;
        validate_footer(self.footer.as_ref())
    }
}

fn validate_body(body: &Text) -> Result<(), Error> {
    validate_text(
        &body.text,
        1024,
        "interactive body must contain 1 to 1024 characters",
    )
}

/// An interactive Flow invitation using Flow message protocol version 3.
#[derive(Clone, Serialize)]
pub struct FlowMessage {
    #[serde(skip_serializing_if = "Option::is_none")]
    header: Option<ButtonHeader>,
    body: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    footer: Option<Text>,
    action: Box<FlowAction>,
}

#[derive(Clone, Serialize)]
struct FlowAction {
    name: &'static str,
    parameters: FlowParameters,
}

#[derive(Clone, Serialize)]
struct FlowParameters {
    flow_message_version: &'static str,
    mode: &'static str,
    #[serde(flatten)]
    target: FlowTarget,
    flow_cta: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    flow_token: Option<String>,
    #[serde(flatten)]
    launch: Launch,
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
enum FlowTarget {
    Id { flow_id: FlowId },
    Name { flow_name: String },
}

#[derive(Clone, Serialize)]
#[serde(tag = "flow_action", rename_all = "snake_case")]
enum Launch {
    Navigate {
        #[serde(skip_serializing_if = "Option::is_none")]
        flow_action_payload: Option<InitialScreen>,
    },
    DataExchange,
}

#[derive(Clone, Serialize)]
struct InitialScreen {
    screen: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

impl FlowMessage {
    fn new(target: FlowTarget) -> Self {
        Self {
            header: None,
            body: Text {
                text: String::new(),
            },
            footer: None,
            action: Box::new(FlowAction {
                name: "flow",
                parameters: FlowParameters {
                    flow_message_version: "3",
                    mode: "published",
                    target,
                    flow_cta: String::new(),
                    flow_token: None,
                    launch: Launch::Navigate {
                        flow_action_payload: None,
                    },
                },
            }),
        }
    }

    /// Adds a header. Media IDs must belong to the sending phone.
    pub fn header(mut self, header: impl Into<ButtonHeader>) -> Self {
        self.header = Some(header.into());
        self
    }

    /// Sets the required body text.
    pub fn body(mut self, text: impl Into<String>) -> Self {
        self.body.text = text.into();
        self
    }

    /// Sets the call to action. Use at most 30 characters without emoji.
    pub fn cta(mut self, text: impl Into<String>) -> Self {
        self.action.parameters.flow_cta = text.into();
        self
    }

    /// Sets an opaque correlation token. Never include credentials or personal data.
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.action.parameters.flow_token = Some(token.into());
        self
    }

    /// Sends the draft instead of the published version.
    pub fn draft(mut self) -> Self {
        self.action.parameters.mode = "draft";
        self
    }

    /// Opens a specific entry screen, replacing any previous launch action.
    pub fn navigate(mut self, screen: impl Into<String>) -> Self {
        self.action.parameters.launch = Launch::Navigate {
            flow_action_payload: Some(InitialScreen {
                screen: screen.into(),
                data: None,
            }),
        };
        self
    }

    /// Opens an entry screen with a nonempty JSON object as input.
    pub fn navigate_with(mut self, screen: impl Into<String>, data: Value) -> Self {
        self.action.parameters.launch = Launch::Navigate {
            flow_action_payload: Some(InitialScreen {
                screen: screen.into(),
                data: Some(data),
            }),
        };
        self
    }

    /// Asks the configured data endpoint to initialize the Flow, replacing navigation.
    pub fn data_exchange(mut self) -> Self {
        self.action.parameters.launch = Launch::DataExchange;
        self
    }

    pub(super) fn validate(
        &self,
        phone: &PhoneNumberId,
        account: Option<&crate::BusinessAccountId>,
    ) -> Result<(), Error> {
        if let Some(header) = &self.header {
            header.validate(phone)?;
        }
        validate_body(&self.body)?;
        validate_footer(self.footer.as_ref())?;
        let params = &self.action.parameters;
        if let FlowTarget::Id { flow_id } = &params.target {
            flow_id.check_account(account)?;
        }
        validate_text(
            &params.flow_cta,
            30,
            "Flow call to action must contain 1 to 30 characters",
        )?;
        if matches!(&params.target, FlowTarget::Name{flow_name} if flow_name.trim().is_empty())
            || params
                .flow_token
                .as_ref()
                .is_some_and(|token| token.trim().is_empty())
        {
            return Err(Error::InvalidMessage(
                "Flow names and tokens cannot be blank",
            ));
        }
        if let Launch::Navigate {
            flow_action_payload: Some(payload),
        } = &params.launch
            && (payload.screen.trim().is_empty()
                || payload
                    .data
                    .as_ref()
                    .is_some_and(|data| !matches!(data,Value::Object(map) if !map.is_empty())))
        {
            return Err(Error::InvalidMessage(
                "Flow navigation requires a screen and any supplied data must be a nonempty object",
            ));
        }
        Ok(())
    }
}

macro_rules! interactive_message {
    ($builder:ident,$kind:ident) => {
        impl $builder {
            /// Sets optional footer text of up to 60 characters.
            pub fn footer(mut self, text: impl Into<String>) -> Self {
                self.footer = Some(Text { text: text.into() });
                self
            }
        }

        impl From<$builder> for Message {
            fn from(message: $builder) -> Self {
                Self::Interactive {
                    interactive: InteractiveMessage(InteractiveKind::$kind(message)),
                }
            }
        }
    };
}
interactive_message!(ProductMessage, Product);
interactive_message!(ProductListMessage, ProductList);
interactive_message!(CatalogMessage, CatalogMessage);
interactive_message!(FlowMessage, Flow);
