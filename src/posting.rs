//! The one send: a User Message posted to the Party, and the Signal it
//! answers held against what was sent.

use http::endpoint::Offer;
use net::Endpoint;
use net::http::{Request, Response};
use transport::error::{Result, protocol_error};

use crate::{As4Transport, SCHEMES, Signal, UserMessage, mime};

impl As4Transport {
    /// The one send: one User Message, its bytes taken, posted and its
    /// Receipt verified.
    pub(crate) fn post(&self, target: &str, bytes: Vec<u8>, key: Option<&str>) -> Result<()> {
        let endpoint = Endpoint::parse_under(self.resolve(target), &SCHEMES)?;
        let message = self.template.fresh(key);
        let attachments = vec![(message.payload_cid.clone(), bytes)];
        let envelope = self
            .receipting
            .signer
            .sign(message.envelope(), &attachments)?;
        let (content_type, body) = mime::pack(envelope, attachments);
        let request = Request {
            body,
            ..Request::new("POST", endpoint.path())
                .header(codec::header::HOST, &endpoint.authority())
                .header(codec::header::CONTENT_TYPE, &content_type)
        };
        let response =
            self.connections
                .exchange(&endpoint, self.timeout, Offer::Http11, &request)?;
        self.verify_receipt(&response, &message)
    }

    /// The Signal the Party answered, held against what was sent.
    pub(crate) fn verify_receipt(&self, response: &Response, sent: &UserMessage) -> Result<()> {
        let content_type = response
            .header_value(codec::header::CONTENT_TYPE)
            .unwrap_or_default();
        let signal =
            mime::unpack(content_type, &response.body).and_then(|(envelope, attachments)| {
                self.receipting.signer.verify(&envelope, &attachments)?;
                Signal::from_envelope(&envelope)
            });
        http::status::answered(response.status, || {
            let why = match &signal {
                Ok(Signal::Error {
                    code, description, ..
                }) => format!("{code}: {description}"),
                _ => String::from("no signal in the answer"),
            };
            format!("the Party answered {} — {why}", response.status)
        })?;
        match signal? {
            Signal::Receipt { ref_to, .. } if ref_to == sent.message_id => Ok(()),
            Signal::Receipt { ref_to, .. } => Err(protocol_error(format!(
                "a receipt for {ref_to}, not for {}",
                sent.message_id
            ))),
            Signal::Error {
                code, description, ..
            } => Err(protocol_error(format!(
                "the Party refused the message: {code}: {description}"
            ))),
        }
    }
}
