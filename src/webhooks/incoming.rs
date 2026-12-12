use std::sync::Arc;

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::{Error, Value};

use crate::{Contact, MediaId, MessageId, PhoneNumberId, WhatsAppId};

/// The message referenced by an incoming message.
#[derive(Clone, Deserialize)]
pub struct IncomingReply {
    /// The identifier of the original message.
    pub id: Option<MessageId>,
    /// The WhatsApp ID of the original sender.
    pub from: Option<WhatsAppId>,
}

/// Forwarding flags reported in the incoming message context.
#[derive(Clone, Copy, Default, Deserialize)]
pub struct Forwarding {
    /// Whether the message was forwarded, when Meta provides this flag.
    pub forwarded: Option<bool>,
    /// Whether Meta marked the message as frequently forwarded.
    pub frequently_forwarded: Option<bool>,
}

/// An incoming individual WhatsApp message.
#[derive(Clone)]
pub struct IncomingMessage {
    /// Identifier which can be used to reply or mark the message as read.
    pub id: MessageId,
    /// WhatsApp sender number, when available.
    pub from: Option<WhatsAppId>,
    /// Business-scoped sender ID, when available.
    pub from_user_id: Option<WhatsAppId>,
    /// Parent business-scoped sender ID, when available.
    pub from_parent_user_id: Option<WhatsAppId>,
    /// Unix time in seconds encoded as a string by Meta.
    pub timestamp: String,
    /// Reply context when Meta includes it.
    pub context: Option<IncomingReply>,
    content: IncomingContent,
    forwarding: Forwarding,
    raw: Arc<Value>,
}

impl IncomingMessage {
    /// Returns the message content.
    pub fn content(&self) -> &IncomingContent {
        &self.content
    }

    /// Returns the sender's number or, when absent, a business-scoped sender ID.
    pub fn sender(&self) -> Option<&WhatsAppId> {
        self.from
            .as_ref()
            .or(self.from_user_id.as_ref())
            .or(self.from_parent_user_id.as_ref())
    }

    /// Returns the original message ID from the reply context, if present.
    ///
    /// Reaction targets are available through [Self::reaction].
    pub fn original_message_id(&self) -> Option<&MessageId> {
        self.context.as_ref()?.id.as_ref()
    }

    /// Returns the forwarding metadata and preserves absent flags.
    pub fn forwarding(&self) -> Forwarding {
        self.forwarding
    }

    /// Borrows the original message object, including any unmodeled fields.
    ///
    /// The raw object can contain personal data and temporary URLs.
    pub fn raw(&self) -> &Value {
        &self.raw
    }

    /// Returns the text body or an empty string for other message types.
    ///
    /// Use [Self::as_text] to distinguish an empty text body from another message type.
    pub fn text(&self) -> &str {
        self.as_text().unwrap_or_default()
    }

    /// Returns the text body if this is a text message.
    pub fn as_text(&self) -> Option<&str> {
        match &self.content {
            IncomingContent::Text(body) => Some(body),
            _ => None,
        }
    }

    /// Returns the image reference and caption, if present.
    pub fn image(&self) -> Option<&IncomingCaptionedMedia> {
        match &self.content {
            IncomingContent::Image(image) => Some(image),
            _ => None,
        }
    }

    /// Returns the video reference and caption, if present.
    pub fn video(&self) -> Option<&IncomingCaptionedMedia> {
        match &self.content {
            IncomingContent::Video(video) => Some(video),
            _ => None,
        }
    }

    /// Returns the audio reference and voice-message flag, if present.
    pub fn audio(&self) -> Option<&IncomingAudio> {
        match &self.content {
            IncomingContent::Audio(audio) => Some(audio),
            _ => None,
        }
    }

    /// Returns the document reference and metadata, if present.
    pub fn document(&self) -> Option<&IncomingDocument> {
        match &self.content {
            IncomingContent::Document(document) => Some(document),
            _ => None,
        }
    }

    /// Returns the sticker reference and animation flag, if present.
    pub fn sticker(&self) -> Option<&IncomingSticker> {
        match &self.content {
            IncomingContent::Sticker(sticker) => Some(sticker),
            _ => None,
        }
    }

    /// Returns the shared location, if present.
    pub fn location(&self) -> Option<&IncomingLocation> {
        match &self.content {
            IncomingContent::Location(location) => Some(location),
            _ => None,
        }
    }

    /// Returns contact cards shared in the message.
    pub fn contacts(&self) -> Option<&[Contact]> {
        match &self.content {
            IncomingContent::Contacts(contacts) => Some(contacts),
            _ => None,
        }
    }

    /// Returns the reaction target and emoji, if present.
    pub fn reaction(&self) -> Option<&IncomingReaction> {
        match &self.content {
            IncomingContent::Reaction(reaction) => Some(reaction),
            _ => None,
        }
    }

    /// Returns a reply to an interactive button or list message.
    pub fn interactive_reply(&self) -> Option<&InteractiveReply> {
        match &self.content {
            IncomingContent::InteractiveReply(reply) => Some(reply),
            _ => None,
        }
    }

    /// The customer's order. Verify every line against your own catalog before fulfillment.
    pub fn order(&self) -> Option<&IncomingOrder> {
        match &self.content {
            IncomingContent::Order(order) => Some(order),
            _ => None,
        }
    }

    /// The product referenced by a customer inquiry, when identifiable.
    /// Unrecognized context remains available in [Self::raw].
    pub fn referred_product(&self) -> Option<ReferredProduct> {
        ReferredProduct::deserialize(&self.raw["context"]["referred_product"]).ok()
    }

    /// The submitted Flow data. Check the sender, original message and token before use.
    pub fn flow_response(&self) -> Option<&FlowResponse> {
        match &self.content {
            IncomingContent::Flow(response) => Some(response),
            _ => None,
        }
    }

    /// Returns a reply to a template's quick-reply button.
    pub fn template_quick_reply(&self) -> Option<&TemplateQuickReply> {
        match &self.content {
            IncomingContent::TemplateQuickReply(reply) => Some(reply),
            _ => None,
        }
    }
}

/// Typed content from an incoming WhatsApp message.
#[derive(Clone)]
#[non_exhaustive]
pub enum IncomingContent {
    /// Free-form text.
    Text(String),
    /// An image attachment.
    Image(IncomingCaptionedMedia),
    /// A video attachment.
    Video(IncomingCaptionedMedia),
    /// An audio attachment or voice message.
    Audio(IncomingAudio),
    /// A document attachment.
    Document(IncomingDocument),
    /// A static or animated sticker.
    Sticker(IncomingSticker),
    /// A location the user shared.
    Location(IncomingLocation),
    /// Contact cards the user shared.
    Contacts(Vec<Contact>),
    /// A reaction to another message.
    Reaction(IncomingReaction),
    /// A button or list selection.
    InteractiveReply(InteractiveReply),
    /// A customer submitted a cart.
    Order(IncomingOrder),
    /// A customer submitted a Flow.
    Flow(FlowResponse),
    /// A quick reply to a template.
    TemplateQuickReply(TemplateQuickReply),
}

/// Untrusted catalog and retailer identifiers in a product inquiry.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct ReferredProduct {
    /// Reported product catalog.
    pub catalog_id: crate::CatalogId,
    /// Merchant-defined item identifier.
    pub product_retailer_id: crate::ProductRetailerId,
}

/// Order submitted from a catalog or product message.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct IncomingOrder {
    /// Reported product catalog.
    pub catalog_id: crate::CatalogId,
    /// Optional customer note.
    pub text: Option<String>,
    /// Unverified line items.
    pub product_items: Vec<OrderItem>,
}

/// A customer-reported order line. Recompute prices using your own records.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct OrderItem {
    /// Merchant-defined item identifier.
    pub product_retailer_id: crate::ProductRetailerId,
    /// Requested quantity.
    pub quantity: u64,
    /// Exact JSON number. Convert its string representation to your decimal type.
    pub item_price: serde_json::Number,
    /// Reported currency code.
    pub currency: String,
}

/// Untrusted data submitted through a WhatsApp Flow.
#[derive(Clone)]
pub struct FlowResponse(Value);

impl FlowResponse {
    /// Returns the correlation token, if present. A token alone does not authorize an action.
    pub fn token(&self) -> Option<&str> {
        self.0["flow_token"].as_str()
    }

    /// Returns the submitted object, including its token. Treat it as sensitive.
    pub fn data(&self) -> &Value {
        &self.0
    }

    /// Decodes the submitted object without exposing field values in errors.
    pub fn deserialize<T: DeserializeOwned>(&self) -> Result<T, crate::Error> {
        T::deserialize(&self.0).map_err(|_| crate::Error::InvalidWebhookPayload)
    }
}

/// A reference to media received from a user.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct IncomingMedia {
    /// Meta's media ID. Retrieve it through the receiving phone's connection.
    pub id: MediaId,
    /// The observed MIME type, when supplied.
    pub mime_type: Option<String>,
    /// Meta's reported SHA-256 checksum, when supplied.
    pub sha256: Option<String>,
    /// A temporary URL, when supplied. Use the media ID to fetch the content safely.
    pub url: Option<String>,
}

/// Metadata of an incoming image or video.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct IncomingCaptionedMedia {
    /// Media reference.
    #[serde(flatten)]
    pub media: IncomingMedia,
    /// Caption supplied by the sender.
    pub caption: Option<String>,
}

/// Metadata of an incoming audio message.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct IncomingAudio {
    /// Media reference.
    #[serde(flatten)]
    pub media: IncomingMedia,
    /// Whether the sender recorded the audio as a voice message, when supplied.
    pub voice: Option<bool>,
}

/// Metadata of an incoming document message.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct IncomingDocument {
    /// Media reference.
    #[serde(flatten)]
    pub media: IncomingMedia,
    /// Caption supplied by the sender.
    pub caption: Option<String>,
    /// File name supplied by the sender. Treat it as display data.
    pub filename: Option<String>,
}

/// Metadata of an incoming sticker.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct IncomingSticker {
    /// Media reference.
    #[serde(flatten)]
    pub media: IncomingMedia,
    /// Whether the sticker is animated, when supplied.
    pub animated: Option<bool>,
}

/// A location shared by the sender.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct IncomingLocation {
    /// Latitude in decimal degrees.
    pub latitude: f64,
    /// Longitude in decimal degrees.
    pub longitude: f64,
    /// Place name, when one was shared.
    pub name: Option<String>,
    /// Street or place address, when one was shared.
    pub address: Option<String>,
    /// Place URL, when one was shared.
    pub url: Option<String>,
}

/// A user reaction to a separate WhatsApp message.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct IncomingReaction {
    /// The message being reacted to.
    pub message_id: MessageId,
    /// The reaction emoji, absent for removals.
    #[serde(default, deserialize_with = "nonempty_emoji")]
    pub emoji: Option<String>,
}

fn nonempty_emoji<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let emoji = Option::<String>::deserialize(deserializer)?;
    Ok(emoji.filter(|emoji| !emoji.is_empty()))
}

/// A selection in an interactive reply button or list message.
///
/// Treat selection identifiers as untrusted input. Check that the sender is authorized
/// for the corresponding action before acting on a selection.
#[derive(Clone)]
#[non_exhaustive]
pub enum InteractiveReply {
    /// A reply button selection.
    Button(ButtonReply),
    /// A list row selection.
    List(ListReply),
}

/// The user's reply button selection.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct ButtonReply {
    /// Identifier of the chosen button.
    pub id: String,
    /// Title of the chosen button.
    pub title: String,
}

/// The user's list row selection.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct ListReply {
    /// Identifier of the chosen row.
    pub id: String,
    /// Title of the chosen row.
    pub title: String,
    /// Description of the chosen row, when supplied.
    pub description: Option<String>,
}

/// A selection from a template's quick-reply button.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct TemplateQuickReply {
    /// The configured button payload returned by Meta. Validate it before acting on it.
    pub payload: String,
    /// The button label displayed to the user.
    pub text: String,
}

#[derive(Deserialize)]
struct Envelope {
    id: MessageId,
    from: Option<WhatsAppId>,
    from_user_id: Option<WhatsAppId>,
    from_parent_user_id: Option<WhatsAppId>,
    timestamp: String,
    context: Option<Context>,
}

#[derive(Deserialize)]
struct Context {
    #[serde(flatten)]
    reply: IncomingReply,
    #[serde(flatten)]
    forwarding: Forwarding,
}

#[derive(Deserialize)]
struct TextBody {
    body: String,
}

impl<'de> Deserialize<'de> for IncomingMessage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(deserializer)?;
        Self::from_raw(raw).map_err(D::Error::custom)
    }
}

impl IncomingMessage {
    pub(super) fn bind_catalog(&mut self, account: &crate::BusinessAccountId) {
        if let IncomingContent::Order(order) = &mut self.content {
            order.catalog_id.bind(account);
        }
    }
    pub(super) fn bind_media(&mut self, phone: &PhoneNumberId) {
        let media = match &mut self.content {
            IncomingContent::Image(payload) | IncomingContent::Video(payload) => &mut payload.media,
            IncomingContent::Audio(payload) => &mut payload.media,
            IncomingContent::Document(payload) => &mut payload.media,
            IncomingContent::Sticker(payload) => &mut payload.media,
            _ => return,
        };
        media.id.bind_to(phone);
    }

    pub(super) fn from_raw(raw: Value) -> serde_json::Result<Self> {
        let envelope = Envelope::deserialize(&raw)?;
        let (context, forwarding) = envelope.context.map_or_else(
            || (None, Forwarding::default()),
            |context| (Some(context.reply), context.forwarding),
        );
        let content = content(&raw)?;
        Ok(Self {
            id: envelope.id,
            from: envelope.from,
            from_user_id: envelope.from_user_id,
            from_parent_user_id: envelope.from_parent_user_id,
            timestamp: envelope.timestamp,
            context,
            content,
            forwarding,
            raw: Arc::new(raw),
        })
    }
}

fn content(raw: &Value) -> serde_json::Result<IncomingContent> {
    use IncomingContent::*;

    // Untagged text was accepted by IncomingMessage's v0.1 Deserialize implementation.
    let kind = raw.get("type").map(|value| value.as_str().unwrap_or(""));
    Ok(match kind {
        Some("text") | None => Text(field::<TextBody>(raw, "text")?.body),
        Some("image") => Image(field(raw, "image")?),
        Some("video") => Video(field(raw, "video")?),
        Some("audio") => Audio(field(raw, "audio")?),
        Some("document") => Document(field(raw, "document")?),
        Some("sticker") => Sticker(field(raw, "sticker")?),
        Some("location") => Location(field(raw, "location")?),
        Some("contacts") => Contacts(field(raw, "contacts")?),
        Some("reaction") => Reaction(field(raw, "reaction")?),
        Some("order") => Order(field(raw, "order")?),
        Some("interactive")
            if raw["interactive"]["type"] == "nfm_reply"
                && raw["interactive"]["nfm_reply"]["name"] == "flow" =>
        {
            let encoded = raw["interactive"]["nfm_reply"]["response_json"]
                .as_str()
                .ok_or_else(|| Error::missing_field("response_json"))?;
            let data: Value = serde_json::from_str(encoded)
                .map_err(|_| Error::custom("invalid Flow response"))?;
            if !data.is_object() {
                return Err(Error::custom("expected a Flow response object"));
            }
            Flow(FlowResponse(data))
        }
        Some("interactive") => InteractiveReply(interactive(raw)?),
        Some("button") => TemplateQuickReply(field(raw, "button")?),
        _ => return Err(Error::custom("unsupported WhatsApp message type")),
    })
}

fn interactive(raw: &Value) -> serde_json::Result<InteractiveReply> {
    let reply = raw
        .get("interactive")
        .ok_or_else(|| Error::missing_field("interactive"))?;
    match reply.get("type").and_then(Value::as_str) {
        Some("button_reply") => Ok(InteractiveReply::Button(field(reply, "button_reply")?)),
        Some("list_reply") => Ok(InteractiveReply::List(field(reply, "list_reply")?)),
        _ => Err(Error::custom("unsupported WhatsApp interactive reply type")),
    }
}

fn field<T: DeserializeOwned>(raw: &Value, key: &'static str) -> serde_json::Result<T> {
    T::deserialize(raw.get(key).ok_or_else(|| Error::missing_field(key))?)
}
