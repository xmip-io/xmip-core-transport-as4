//! The SOAP 1.2 envelope an AS4 User Message travels in: an `eb:Messaging`
//! header holding one `eb:UserMessage` — `MessageInfo`, `PartyInfo`,
//! `CollaborationInfo`, `PayloadInfo` — over an empty body, the payload
//! referenced by content id and carried as a MIME attachment beside it
//! (ebMS 3.0 Core section 5.2, AS4 profile section 2).
//!
//! Written by hand and read with the estate's flat scan (`codec::xml`), by
//! local name, so a Party's prefix — `eb:`, `eb3:`, `ns2:` — does not
//! matter; what matters is the element (ADR-0044).

use std::fmt;

use codec::civil::CivilTime;
use codec::xml::{self, escape};
use codec::{hex, random};
use transport::error::{Result, protocol_error};
use xcore::{Clock, SystemClock};

/// The ebMS 3.0 core namespace.
pub const EBMS: &str = "http://docs.oasis-open.org/ebxml-msg/ebms/v3.0/ns/core/200704/";
/// The SOAP 1.2 envelope namespace.
pub const SOAP: &str = "http://www.w3.org/2003/05/soap-envelope";
/// The content id the payload attachment carries.
pub const PAYLOAD_CID: &str = "payload@xmip";

const INITIATOR: &str = "http://docs.oasis-open.org/ebxml-msg/ebms/v3.0/ns/core/200704/initiator";
const RESPONDER: &str = "http://docs.oasis-open.org/ebxml-msg/ebms/v3.0/ns/core/200704/responder";

/// One User Message as its header describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMessage {
    pub message_id: String,
    pub timestamp: String,
    pub from: String,
    pub to: String,
    pub service: String,
    pub action: String,
    pub conversation_id: String,
    /// The content id of the payload part, without `cid:`.
    pub payload_cid: String,
    /// The `type` both party ids carry, where a profile gives them one.
    pub party_type: Option<String>,
    /// The `type` the service carries, where a profile gives it one.
    pub service_type: Option<String>,
    /// The agreement the exchange is under, where a profile names one.
    pub agreement: Option<String>,
    /// The message properties, name and value, in order.
    pub properties: Vec<(String, String)>,
    /// The payload part's properties, name and value, in order.
    pub payload_properties: Vec<(String, String)>,
}

impl UserMessage {
    /// A message from `from` to `to` under `service` and `action`, its
    /// payload in the attachment [`PAYLOAD_CID`].
    #[must_use]
    pub fn new(from: &str, to: &str, service: &str, action: &str) -> Self {
        let message_id = next_id();
        Self {
            conversation_id: message_id.clone(),
            message_id,
            timestamp: timestamp_now(),
            from: from.to_string(),
            to: to.to_string(),
            service: service.to_string(),
            action: action.to_string(),
            payload_cid: PAYLOAD_CID.to_string(),
            party_type: None,
            service_type: None,
            agreement: None,
            properties: Vec::new(),
            payload_properties: vec![(
                "MimeType".to_string(),
                "application/octet-stream".to_string(),
            )],
        }
    }

    /// This message again as a new one: a new timestamp, everything else as
    /// it was — what a Send Location does with the message it was
    /// configured with, per send. Its `eb:MessageId`, and the conversation
    /// it opens, is formed from `key` where there is one
    /// ([`message_id_of`]): the same on every attempt of one delivery,
    /// which a receiving MSH detects a duplicate by and receipts again
    /// rather than deliver again. Where there is none, it is new.
    ///
    /// Only what is kept is copied: until 2026-12-09 the whole message was
    /// cloned and its id, conversation and timestamp dropped, and a keyed
    /// send drew a random id only to replace it.
    #[must_use]
    pub fn fresh(&self, key: Option<&str>) -> Self {
        let message_id = key.map_or_else(next_id, message_id_of);
        Self {
            conversation_id: message_id.clone(),
            message_id,
            timestamp: timestamp_now(),
            from: self.from.clone(),
            to: self.to.clone(),
            service: self.service.clone(),
            action: self.action.clone(),
            payload_cid: self.payload_cid.clone(),
            party_type: self.party_type.clone(),
            service_type: self.service_type.clone(),
            agreement: self.agreement.clone(),
            properties: self.properties.clone(),
            payload_properties: self.payload_properties.clone(),
        }
    }

    /// The `eb:UserMessage` element alone, as the envelope and the Receipt
    /// both carry it: written where it goes, never a text of its own.
    #[must_use]
    pub const fn element(&self) -> Element<'_> {
        Element(self)
    }

    /// The whole envelope: the header with this message, an empty body.
    #[must_use]
    pub fn envelope(&self) -> String {
        wrap(self.element())
    }

    /// The User Message an envelope carries.
    ///
    /// # Errors
    /// Where the envelope has no `UserMessage`, or one without its message
    /// id, parties or payload reference.
    pub fn from_envelope(envelope: &str) -> Result<Self> {
        let user = xml::content(envelope, "UserMessage")?
            .ok_or_else(|| protocol_error("an envelope with no UserMessage in it"))?;
        let required = |name: &str| {
            xml::text(user, name)?
                .filter(|text| !text.is_empty())
                .ok_or_else(|| protocol_error(format!("a UserMessage with no {name}")))
        };
        let party = |side: &str| {
            xml::content(user, side)?
                .map(|party| xml::text(party, "PartyId"))
                .transpose()?
                .flatten()
                .ok_or_else(|| protocol_error(format!("a UserMessage with no {side} party")))
        };
        let href = xml::attribute(user, "PartInfo", "href")?
            .ok_or_else(|| protocol_error("a UserMessage with no payload reference"))?;
        Ok(Self {
            message_id: required("MessageId")?,
            timestamp: xml::text(user, "Timestamp")?.unwrap_or_default(),
            from: party("From")?,
            to: party("To")?,
            service: required("Service")?,
            action: required("Action")?,
            conversation_id: xml::text(user, "ConversationId")?.unwrap_or_default(),
            payload_cid: href.trim_prefix("cid:").to_string(),
            party_type: match xml::content(user, "From")? {
                Some(from) => xml::attribute(from, "PartyId", "type")?,
                None => None,
            },
            service_type: xml::attribute(user, "Service", "type")?,
            agreement: xml::text(user, "AgreementRef")?,
            properties: xml::content(user, "MessageProperties")?
                .map(properties)
                .transpose()?
                .unwrap_or_default(),
            payload_properties: xml::content(user, "PartInfo")?
                .map(properties)
                .transpose()?
                .unwrap_or_default(),
        })
    }
}

/// The `eb:UserMessage` element of one message, written straight into the
/// envelope or the Receipt that carries it ([`UserMessage::element`]).
#[derive(Clone, Copy, Debug)]
pub struct Element<'m>(&'m UserMessage);

impl fmt::Display for Element<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = self.0;
        let party_type = Typed(message.party_type.as_deref());
        write!(
            f,
            "<eb:UserMessage><eb:MessageInfo><eb:Timestamp>{}</eb:Timestamp>\
             <eb:MessageId>{}</eb:MessageId></eb:MessageInfo>\
             <eb:PartyInfo><eb:From><eb:PartyId{party_type}>{}</eb:PartyId>\
             <eb:Role>{INITIATOR}</eb:Role></eb:From><eb:To><eb:PartyId{party_type}>{}\
             </eb:PartyId><eb:Role>{RESPONDER}</eb:Role></eb:To></eb:PartyInfo>\
             <eb:CollaborationInfo>",
            escape(&message.timestamp),
            escape(&message.message_id),
            escape(&message.from),
            escape(&message.to),
        )?;
        if let Some(agreement) = &message.agreement {
            write!(
                f,
                "<eb:AgreementRef>{}</eb:AgreementRef>",
                escape(agreement)
            )?;
        }
        write!(
            f,
            "<eb:Service{}>{}</eb:Service><eb:Action>{}</eb:Action>\
             <eb:ConversationId>{}</eb:ConversationId></eb:CollaborationInfo>",
            Typed(message.service_type.as_deref()),
            escape(&message.service),
            escape(&message.action),
            escape(&message.conversation_id),
        )?;
        property_elements(f, "MessageProperties", &message.properties)?;
        write!(
            f,
            "<eb:PayloadInfo><eb:PartInfo href=\"cid:{}\">",
            escape(&message.payload_cid)
        )?;
        property_elements(f, "PartProperties", &message.payload_properties)?;
        f.write_str("</eb:PartInfo></eb:PayloadInfo></eb:UserMessage>")
    }
}

/// ` type="…"` where a type is given, nothing where none is.
struct Typed<'a>(Option<&'a str>);

impl fmt::Display for Typed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .map_or(Ok(()), |kind| write!(f, " type=\"{}\"", escape(kind)))
    }
}

/// `properties` as `eb:Property` elements, in order, inside one `eb:{list}`;
/// nothing where there are none.
fn property_elements(
    f: &mut fmt::Formatter<'_>,
    list: &str,
    properties: &[(String, String)],
) -> fmt::Result {
    if properties.is_empty() {
        return Ok(());
    }
    write!(f, "<eb:{list}>")?;
    for (name, value) in properties {
        write!(
            f,
            "<eb:Property name=\"{}\">{}</eb:Property>",
            escape(name),
            escape(value)
        )?;
    }
    write!(f, "</eb:{list}>")
}

/// Every `Property` element in `within`, its `name` attribute and its
/// text, in order; one that closed itself (`<x/>`) or is unnamed is passed
/// over.
///
/// # Errors
///
/// A name or text holds an entity XML does not define, or `within` is not
/// XML to its end.
fn properties(within: &str) -> Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    for property in xml::elements(within, "Property") {
        let property = property?;
        if property.closed_itself() {
            continue;
        }
        if let Some(name) = property.attribute("name")? {
            found.push((name, property.text()?));
        }
    }
    Ok(found)
}

/// `messaging` as the header of a SOAP 1.2 envelope with an empty body.
#[must_use]
pub fn wrap(messaging: impl fmt::Display) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <S12:Envelope xmlns:S12=\"{SOAP}\" xmlns:eb=\"{EBMS}\"><S12:Header>\
         <eb:Messaging S12:mustUnderstand=\"true\">{messaging}</eb:Messaging>\
         </S12:Header><S12:Body/></S12:Envelope>"
    )
}

/// The `eb:MessageId` a keyed message carries: `key@xmip`, the form of
/// every message id this crate writes.
#[must_use]
pub fn message_id_of(key: &str) -> String {
    format!("{key}@xmip")
}

/// A message id no other message carries: 128 random bits in hex, `@xmip`.
/// Peppol's Standard Business Document header takes its instance
/// identifier here.
#[must_use]
pub fn next_id() -> String {
    format!("{}@xmip", hex::encode(&random::array::<16>()))
}

/// The `eb:Timestamp` a message or a signal made now carries: RFC 3339 in
/// UTC to the second, off the one clock (`xcore::Clock`). Peppol's Standard
/// Business Document header takes its creation time here.
#[must_use]
pub fn timestamp_now() -> String {
    CivilTime::from_unix(SystemClock.unix_seconds()).rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_message_reads_back_off_the_envelope_it_wrote() {
        let message = UserMessage::new("Buyer & Co", "Seller", "urn:svc", "Submit");
        let envelope = message.envelope();
        assert!(envelope.contains("<eb:PartyId>Buyer &amp; Co</eb:PartyId>"));
        assert!(envelope.contains("href=\"cid:payload@xmip\""));
        assert_eq!(
            UserMessage::from_envelope(&envelope).expect("read"),
            message
        );
        assert!(message.timestamp.ends_with('Z'));
        assert_eq!(message.timestamp.len(), 20);
        assert_ne!(
            message.message_id,
            UserMessage::new("a", "b", "c", "d").message_id
        );
    }

    #[test]
    fn a_party_prefix_does_not_matter_and_a_hollow_envelope_is_refused() {
        let theirs = "<S:Envelope xmlns:S=\"x\"><S:Header><ns2:Messaging><ns2:UserMessage>\
            <ns2:MessageInfo><ns2:MessageId>1@them</ns2:MessageId></ns2:MessageInfo>\
            <ns2:PartyInfo><ns2:From><ns2:PartyId type=\"urn:x\">A</ns2:PartyId></ns2:From>\
            <ns2:To><ns2:PartyId>B</ns2:PartyId></ns2:To></ns2:PartyInfo>\
            <ns2:CollaborationInfo><ns2:Service type=\"t\">s</ns2:Service><ns2:Action>a\
            </ns2:Action></ns2:CollaborationInfo><ns2:PayloadInfo><ns2:PartInfo \
            href=\"cid:p1\"/></ns2:PayloadInfo></ns2:UserMessage></ns2:Messaging>\
            </S:Header><S:Body/></S:Envelope>";
        let read = UserMessage::from_envelope(theirs).expect("read");
        assert_eq!(read.message_id, "1@them");
        assert_eq!(read.from, "A");
        assert_eq!(read.to, "B");
        assert_eq!(read.payload_cid, "p1");
        assert_eq!(read.conversation_id, "");
        assert!(UserMessage::from_envelope(&wrap("")).is_err());
        assert!(UserMessage::from_envelope("<eb:UserMessage/>").is_err());
        let no_href = theirs.replace(" href=\"cid:p1\"", "");
        assert!(UserMessage::from_envelope(&no_href).is_err());
    }

    #[test]
    fn a_profile_shapes_the_message_and_reads_back_and_a_fresh_one_is_new() {
        let mut message = UserMessage::new("0088:1", "0088:2", "urn:proc", "urn:doc");
        message.party_type = Some("urn:fdc:peppol.eu:2017:identifiers:ap".to_string());
        message.service_type = Some("cenbii-procid-ubl".to_string());
        message.agreement = Some("urn:agreement".to_string());
        message.properties = vec![
            ("originalSender".to_string(), "0088:1".to_string()),
            ("finalRecipient".to_string(), "0088:2".to_string()),
        ];
        message.payload_properties.push((
            "CompressionType".to_string(),
            "application/gzip".to_string(),
        ));
        let envelope = message.envelope();
        assert!(envelope.contains("<eb:PartyId type=\"urn:fdc:peppol.eu:2017:identifiers:ap\">"));
        assert!(envelope.contains("<eb:Service type=\"cenbii-procid-ubl\">urn:proc</eb:Service>"));
        assert!(envelope.contains("<eb:Property name=\"finalRecipient\">0088:2</eb:Property>"));
        assert_eq!(
            UserMessage::from_envelope(&envelope).expect("read"),
            message
        );
        let again = message.fresh(None);
        assert_ne!(again.message_id, message.message_id);
        assert_eq!(again.conversation_id, again.message_id);
        assert_eq!(again.properties, message.properties);
        assert_eq!(
            properties("<p:Property name=\"a\">1</p:Property><Property/><Property name=\"b\"/>")
                .expect("read"),
            vec![("a".to_string(), "1".to_string())]
        );
    }
}
