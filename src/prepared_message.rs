use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    BusinessAccountId, CorrelationId, Error, Message, MessageId, PhoneNumberId, WhatsAppClient,
    WhatsAppId,
};

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct PreparedMessage {
    connection: String,
    phone: PhoneNumberId,
    account: Option<BusinessAccountId>,
    payload: Value,
}

impl PreparedMessage {
    pub(crate) fn new(client: &WhatsAppClient, message: Message) -> Result<Self, Error> {
        let connection = client
            .connection_name()
            .ok_or(Error::UnknownConnection)?
            .to_owned();
        message.validate(client.phone_number_id(), client.business_account_id())?;
        let payload = serde_json::to_value(message).map_err(|_| Error::Serialization)?;
        Ok(Self {
            connection,
            phone: client.phone_number_id().clone(),
            account: client.business_account_id().cloned(),
            payload,
        })
    }

    pub(crate) async fn send(
        self,
        recipient: WhatsAppId,
        reply: Option<MessageId>,
        correlation: Option<CorrelationId>,
    ) -> Result<(), Error> {
        let connections = crate::whatsapp_connections()
            .await
            .map_err(|_| Error::ApplicationScope)?;
        let client = connections.connection(&self.connection)?;
        if client.phone_number_id() != &self.phone {
            return Err(Error::WrongPhoneNumber);
        }
        if client.business_account_id() != self.account.as_ref() {
            return Err(Error::WrongBusinessAccount);
        }
        let mut builder = client.to(recipient);
        if let Some(reply) = reply {
            builder = builder.reply_to(reply);
        }
        if let Some(correlation) = correlation {
            builder = builder.correlation_id(correlation);
        }
        builder.send_prepared(&self.payload).await?;
        Ok(())
    }
}
