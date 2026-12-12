use serde::{Deserialize, Serialize};

use crate::{Error, WhatsAppId};

pub(super) fn serialize_outbound<S: serde::Serializer>(
    contacts: &[Contact],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use std::borrow::Cow;

    serializer.collect_seq(contacts.iter().map(|contact| {
        let mut card = Cow::Borrowed(contact);
        if contact.name.components().iter().all(|part| part.is_none()) {
            card.to_mut().name.first_name = Some(contact.name.formatted_name.clone());
        }
        card
    }))
}

/// A contact card shared in a WhatsApp message. Contact fields can contain personal data.
#[derive(Clone, Deserialize, Serialize)]
pub struct Contact {
    /// Name to display on the card.
    #[serde(default)]
    pub name: ContactName,
    /// Birthday in YYYY-MM-DD format.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub birthday: Option<String>,
    /// Postal addresses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<ContactAddress>,
    /// Email addresses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emails: Vec<ContactEmail>,
    /// Organization and job details.
    #[serde(rename = "org", skip_serializing_if = "Option::is_none")]
    pub organization: Option<ContactOrganization>,
    /// Phone numbers and WhatsApp addresses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phones: Vec<ContactPhone>,
    /// Personal or professional websites.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<ContactUrl>,
}

impl Contact {
    /// Starts a contact card with its required display name.
    /// When sent without name components, the full display name also serves as the first name.
    pub fn new(formatted_name: impl Into<String>) -> Self {
        Self {
            name: ContactName {
                formatted_name: formatted_name.into(),
                ..ContactName::default()
            },
            birthday: None,
            addresses: Vec::new(),
            emails: Vec::new(),
            organization: None,
            phones: Vec::new(),
            urls: Vec::new(),
        }
    }

    /// Sets the first name.
    pub fn first_name(mut self, name: impl Into<String>) -> Self {
        self.name.first_name = Some(name.into());
        self
    }

    /// Sets the last name.
    pub fn last_name(mut self, name: impl Into<String>) -> Self {
        self.name.last_name = Some(name.into());
        self
    }

    /// Appends an unlabeled phone number.
    pub fn phone(mut self, phone: impl Into<String>) -> Self {
        self.phones.push(ContactPhone {
            phone: Some(phone.into()),
            ..ContactPhone::default()
        });
        self
    }

    /// Appends an unlabeled email address.
    pub fn email(mut self, email: impl Into<String>) -> Self {
        self.emails.push(ContactEmail {
            email: Some(email.into()),
            ..ContactEmail::default()
        });
        self
    }

    /// Appends a postal address.
    pub fn address(mut self, address: ContactAddress) -> Self {
        self.addresses.push(address);
        self
    }

    /// Sets the contact's organization.
    pub fn organization(mut self, organization: ContactOrganization) -> Self {
        self.organization = Some(organization);
        self
    }

    /// Sets a birthday as a YYYY-MM-DD calendar date.
    pub fn birthday(mut self, birthday: impl Into<String>) -> Self {
        self.birthday = Some(birthday.into());
        self
    }

    /// Appends an unlabeled website.
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.urls.push(ContactUrl {
            url: Some(url.into()),
            ..ContactUrl::default()
        });
        self
    }

    pub(super) fn validate(&self) -> Result<(), Error> {
        if self.name.formatted_name.trim().is_empty() {
            return Err(Error::InvalidMessage(
                "a contact requires a nonempty formatted name",
            ));
        }
        if self
            .name
            .components()
            .into_iter()
            .flatten()
            .any(|part| part.trim().is_empty())
        {
            return Err(Error::InvalidMessage(
                "contact name components cannot be blank",
            ));
        }
        if self
            .birthday
            .as_deref()
            .is_some_and(|date| !valid_birthday(date))
        {
            return Err(Error::InvalidMessage(
                "contact birthday must be a valid YYYY-MM-DD date",
            ));
        }
        if self
            .phones
            .iter()
            .any(|phone| phone.wa_id.is_none() && !any_text([&phone.phone]))
            || self.emails.iter().any(|email| !any_text([&email.email]))
            || self.urls.iter().any(|url| !any_text([&url.url]))
            || self.addresses.iter().any(|address| {
                !any_text([
                    &address.street,
                    &address.city,
                    &address.state,
                    &address.zip,
                    &address.country,
                    &address.country_code,
                ])
            })
            || self
                .organization
                .as_ref()
                .is_some_and(|org| !any_text([&org.company, &org.department, &org.title]))
        {
            return Err(Error::InvalidMessage(
                "contact details must contain a nonempty value",
            ));
        }
        Ok(())
    }
}

fn any_text<'a>(values: impl IntoIterator<Item = &'a Option<String>>) -> bool {
    values
        .into_iter()
        .flatten()
        .any(|value| !value.trim().is_empty())
}

fn valid_birthday(date: &str) -> bool {
    let Some((year, rest)) = date.split_once('-') else {
        return false;
    };
    let Some((month, day)) = rest.split_once('-') else {
        return false;
    };
    if [year, month, day]
        .into_iter()
        .zip([4, 2, 2])
        .any(|(part, length)| {
            part.len() != length || !part.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) =
        (year.parse::<u16>(), month.parse::<u8>(), day.parse::<u8>())
    else {
        return false;
    };
    if year == 0 {
        return false;
    }
    let days = match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// Name fields on a shared contact card.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct ContactName {
    /// The display name of the contact.
    pub formatted_name: String,
    /// First name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    /// Last name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    /// Middle name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub middle_name: Option<String>,
    /// Name prefix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Name suffix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
}

impl ContactName {
    fn components(&self) -> [&Option<String>; 5] {
        [
            &self.first_name,
            &self.last_name,
            &self.middle_name,
            &self.prefix,
            &self.suffix,
        ]
    }
}

/// A postal address on a shared contact card.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct ContactAddress {
    /// Street name, number, and unit as appropriate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street: Option<String>,
    /// City.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    /// State, province, or region.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Postal code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zip: Option<String>,
    /// Country name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Two-letter country code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country_code: Option<String>,
    /// Address label, such as HOME or WORK.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// An email address on a shared contact card.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct ContactEmail {
    /// Email address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Email label, such as HOME or WORK.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// Organization information on a shared contact card.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct ContactOrganization {
    /// Company name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub company: Option<String>,
    /// Department name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub department: Option<String>,
    /// Job title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// A phone number on a shared contact card.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct ContactPhone {
    /// The formatted phone number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    /// Phone label, such as CELL or WORK.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The person's WhatsApp ID, when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wa_id: Option<WhatsAppId>,
}

/// A website on a shared contact card.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct ContactUrl {
    /// Website address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Website label, such as HOME or WORK.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}
