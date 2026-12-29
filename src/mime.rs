//! SOAP with attachments, as AS4 carries a message: a `multipart/related`
//! whose root part is the SOAP 1.2 envelope and whose other parts are the
//! payloads, each named by its `Content-ID` (AS4 profile section 2.1.1,
//! RFC 2387). A Signal Message with nothing attached travels as the
//! envelope alone, `application/soap+xml`.
//!
//! The multipart body is `codec::mime`'s, written and read there for every
//! crate that carries MIME: every part `binary`, the payload on the wire as
//! it is between a boundary no payload from this process contains, and
//! back to the byte. What is AS4's here is which part is the envelope and
//! how the others are named.

use std::borrow::Cow;
use std::iter;
use std::str::Utf8Error;

use codec::mime::{self, Part};
use transport::error::{Result, TransportError, protocol_error};

/// The media type of the envelope part.
const SOAP_TYPE: &str = mime::SOAP;
/// The `Content-Type` of the envelope part, and of an envelope alone:
/// [`SOAP_TYPE`] in UTF-8.
const SOAP_TEXT: &str = "application/soap+xml; charset=utf-8";
/// The content id the envelope part carries.
const ROOT_CID: &str = "envelope@xmip";

/// The media types a Party may write the envelope part in.
const ENVELOPE_TYPES: [&str; 3] = [SOAP_TYPE, mime::TEXT_XML, mime::XML];

/// The parts beside the envelope: each a content id and its bytes.
pub type Attachments = Vec<(String, Vec<u8>)>;

/// `envelope` and `attachments` — each a content id and its bytes — as
/// one body, and the `Content-Type` that describes it: a fixed one for an
/// envelope alone. Both are taken: a payload is copied once, into the body.
#[must_use]
pub fn pack(envelope: String, attachments: Attachments) -> (Cow<'static, str>, Vec<u8>) {
    if attachments.is_empty() {
        return (Cow::Borrowed(SOAP_TEXT), envelope.into_bytes());
    }
    let boundary = mime::boundary();
    let content_type = format!(
        "multipart/related; boundary=\"{boundary}\"; type=\"{SOAP_TYPE}\"; start=\"<{ROOT_CID}>\""
    );
    let parts: Vec<Part> = iter::once(part(ROOT_CID, SOAP_TEXT, envelope.into_bytes()))
        .chain(
            attachments
                .into_iter()
                .map(|(cid, bytes)| part(&cid, mime::OCTET_STREAM, bytes)),
        )
        .collect();
    (Cow::Owned(content_type), mime::write(&boundary, &parts))
}

/// The envelope and the attachments a body carries, read by its
/// `Content-Type`: an envelope alone lent from `body`, never copied.
///
/// # Errors
/// Where the body is neither an envelope nor a multipart, a part has no
/// end, no part is the envelope, or the envelope is not UTF-8 text. The
/// attachments are bytes and come back as they arrived.
pub fn unpack<'b>(content_type: &str, body: &'b [u8]) -> Result<(Cow<'b, str>, Attachments)> {
    let Some(boundary) = mime::parameter(content_type, "boundary") else {
        if is_envelope(content_type) {
            let envelope = str::from_utf8(body).map_err(not_text)?;
            return Ok((Cow::Borrowed(envelope), Vec::new()));
        }
        return Err(protocol_error(format!(
            "a body that is neither SOAP nor multipart/related: {content_type}"
        )));
    };
    let parts =
        mime::read(body, boundary).map_err(|refusal| protocol_error(refusal.to_string()))?;
    let mut envelope = None;
    // Every part but the envelope.
    let mut attachments = Vec::with_capacity(parts.len().saturating_sub(1));
    for part in parts {
        let kind = part.content_type().unwrap_or_default();
        if envelope.is_none() && is_envelope(kind) {
            let text =
                String::from_utf8(part.body).map_err(|refused| not_text(refused.utf8_error()))?;
            envelope = Some(text);
        } else {
            let cid = part.content_id().unwrap_or_default().to_string();
            attachments.push((cid, part.body));
        }
    }
    let envelope =
        envelope.ok_or_else(|| protocol_error("a multipart with no SOAP envelope in it"))?;
    Ok((Cow::Owned(envelope), attachments))
}

/// What an envelope that is not the UTF-8 text SOAP writes it in is
/// refused with: it is never read lossily.
fn not_text(refused: Utf8Error) -> TransportError {
    protocol_error(format!("a SOAP envelope that is not UTF-8 text: {refused}"))
}

/// One part: its type, written `binary`, and its content id.
fn part(cid: &str, content_type: &str, bytes: Vec<u8>) -> Part {
    Part::new(bytes)
        .header(codec::header::CONTENT_TYPE, content_type)
        .header("Content-Transfer-Encoding", "binary")
        .header(codec::header::CONTENT_ID, &format!("<{cid}>"))
}

/// Whether `content_type` is one an envelope part is written in.
fn is_envelope(content_type: &str) -> bool {
    let media = mime::media_type(content_type);
    ENVELOPE_TYPES.contains(&media.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_envelope_and_its_attachments_come_back_off_the_body_they_went_in() {
        let every: Vec<u8> = (0..=255).collect();
        let attachments = vec![
            ("payload@xmip".to_string(), every),
            ("empty@xmip".to_string(), Vec::new()),
            ("crlf@xmip".to_string(), b"\r\n--\r\n".to_vec()),
        ];
        let (content_type, body) = pack("<Envelope/>".to_string(), attachments.clone());
        assert!(content_type.starts_with("multipart/related; boundary=\"=_xmip_"));
        assert!(body.ends_with(b"--\r\n"));
        let (envelope, back) = unpack(&content_type, &body).expect("unpacked");
        assert_eq!(envelope, "<Envelope/>");
        assert_eq!(back, attachments);
    }

    #[test]
    fn a_signal_travels_as_the_envelope_alone() {
        let (content_type, body) = pack("<Receipt/>".to_string(), Vec::new());
        assert_eq!(content_type, "application/soap+xml; charset=utf-8");
        assert_eq!(body, b"<Receipt/>");
        let (envelope, back) = unpack(&content_type, &body).expect("unpacked");
        assert_eq!(envelope, "<Receipt/>");
        assert_eq!(back, [] as [(String, Vec<u8>); 0]);
    }

    #[test]
    fn a_party_body_is_read_as_it_was_written_and_a_hollow_one_refused() {
        let theirs = b"--b1\r\nContent-Type: text/xml\r\n\r\n<E/>\r\n\
            --b1\r\nContent-ID: <p1>\r\nContent-Type: application/octet-stream\r\n\r\nUNA\r\n\
            --b1--\r\n";
        let kind = "Multipart/Related; type=\"text/xml\"; boundary=b1";
        let (envelope, back) = unpack(kind, theirs).expect("unpacked");
        assert_eq!(envelope, "<E/>");
        assert_eq!(back, vec![("p1".to_string(), b"UNA".to_vec())]);
        assert!(unpack(mime::PLAIN_TEXT, b"hello").is_err());
        assert!(unpack(kind, b"--b1\r\nContent-Type: text/xml\r\n\r\n<E/>").is_err());
        assert!(unpack(kind, b"--b1\r\nContent-ID: <p>\r\n\r\nx\r\n--b1--\r\n").is_err());
    }

    #[test]
    fn an_envelope_that_is_not_utf_8_is_refused_and_an_attachment_kept_whole() {
        let refused = unpack(SOAP_TYPE, b"<E>\xff</E>").expect_err("not UTF-8");
        assert!(refused.message.contains("not UTF-8"), "{refused}");
        let bytes = vec![0xff, 0xfe, 0x00];
        let (content_type, body) = pack(
            "<E/>".to_string(),
            vec![("p@xmip".to_string(), bytes.clone())],
        );
        let (_, back) = unpack(&content_type, &body).expect("unpacked");
        assert_eq!(back, vec![("p@xmip".to_string(), bytes)]);
        let theirs = b"--b1\r\nContent-Type: text/xml\r\n\r\n<E>\xfe</E>\r\n--b1--\r\n";
        let kind = "multipart/related; boundary=b1";
        assert!(
            unpack(kind, theirs).is_err(),
            "a multipart's envelope as well"
        );
    }
}
