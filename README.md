# xmip-core-transport-as4

**Receive admission.** A configured Receive Location refuses to start without
a signer that verifies inbound signatures. The built-in unsigned implementation
cannot receive production traffic. Only isolated, single-exchange loopback tests
exercise the unsigned receiver. The wire examples below describe that fixture.

AS4 (Applicability Statement 4) transport: the OASIS ebMS 3.0 (ebXML Messaging Services) profile for the exchange AS2 made ordinary, done in SOAP 1.2 over HTTP. A POST's body is a MIME (Multipurpose Internet Mail Extensions) `multipart/related`: the SOAP envelope as its root part, with the `eb:Messaging` header naming the parties, the service, the action and the payload, and the payload beside it as an attachment by content id. One User Message is one Stream, its parties and its collaboration kept beside it. The far end answers on the same connection with a Signal Message: a Receipt naming the message it took, the proof a Party keeps, or an Error saying why not. A Receive Location answers the Parties that post to it; a Send Location posts to one and refuses the send where no Receipt comes back, the Receipt names another message, or an Error comes instead. A technology of [xmip-core-transport](https://github.com/xmip-io/xmip-core-transport).

## Sending and receiving

The http technology carries the request, the answer and the endpoint. A Party's endpoint, its MSH (Message Service Handler), is read by `net::Endpoint` under the schemes this technology declares, `as4::SCHEMES`: `as4://` is `http://` on the wire, and `as4s://` is `https://`. Peppol reads its access point under them too; `peppol://`, the scheme a Peppol Location's address is written in, is `as4://` there (ADR-0064, amendment 2026-11-10). Requests go on connections kept between them (`http::endpoint::Connections`, offering HTTP/1.1).

A Receive Location binds its listener as its transport is opened (`Configured::listening`) and keeps the connections sending MSHs hold open on it (`http::inbound::Inbound`); each receive takes the next request from whichever of them posts first. `As4Transport::take_next` is that receive with the message it carried, which Peppol's access point takes through. A POST refused as it is read (not AS4, not for this party, not what the profile's check takes) is answered its Error at once, its caller turned away, and the receive goes on for the others (ADR-0018, amendment 2026-11-13).

A profile, Peppol among them, shapes the User Message it sends through `As4Transport::shaped` and checks the one it takes through `As4Transport::checking`. A send without a `service` and an `action` goes under the ebMS test service and action (`declaration::TEST_SERVICE`, `TEST_ACTION`; ebMS 3.0 Core section 5.2.2.8).

## Acknowledgement

A Party waits on its connection for its Receipt until the runtime's whole receive cycle has ended (runtime-model section 5): `As4Transport::take_next`, and `receive` through it. The cycle ends in one of three verdicts (`receipting::Receipting::answer`):

- **Accepted**: the Receipt is written and the message id is remembered for reception awareness.
- **Refused**: an ebMS Error of severity `failure` (ebMS 3.0 Core section 6.7), `EBMS:0101` `FailedAuthentication` for a sender not identified and `EBMS:0004` Other for one not permitted or content refused, answered with HTTP's `401`, `403` or `422` (`http::server::refused`). The sending MSH takes it as final and does not send the message again; the id is not remembered.
- **Failed**: `503` with an ebMS Error `EBMS:0004`, a transient failure the sending MSH retries; the id is not remembered, so the message sent again is delivered.

Reception awareness (AS4 section 3.2) is the sender retrying until a Receipt comes and the receiver never delivering one message twice: a message seen before is receipted again at once and not handed up again. One that is not AS4, not for this party or refused by the profile's check (`checking`, which reads the header and the payload) is answered its Error at once. No round trip is added: the Receipt goes back on the same exchange, only later.

## The deduplication key

A keyed send (`Outgoing::key`) carries the Journey's identifier as the User Message's `eb:MessageId`, `key@xmip` (`envelope::message_id_of`), and the conversation it opens, the same on every attempt on one Journey. A receiving MSH that has seen the id receipts it again and does not deliver it again, as this crate's own receive does (`receipting::Receipting::seen`). An unkeyed `send` carries a random id.

## Security

- **The wire.** A Receive Location entered `as4://` listens in the clear; one entered `as4s://` terminates TLS (Transport Layer Security) with the node's `[provision.receive]` certificate (`http::inbound::Inbound::guarded_by`), and is refused as it binds on a node that names none. A send to an `as4s://` or `https://` endpoint goes over Xmip's TLS (Transport Layer Security), [xmip-core-library-tls](https://github.com/xmip-io/xmip-core-library-tls), through the http technology's, which the `tls` feature turns on and the service links.
- **What it presents.** Nothing. With no frame declared, a Location that names a secret is refused at node start. The envelope and the Receipt go out as they are: the one `Signer` is `signer::Unsigned`, the exchange two Xmip nodes on one wire agree on, and nothing hands the crate another.
- **Not spoken yet.** WS-Security (Web Services Security), the XML Signature over the `eb:Messaging` header and every attachment that the AS4 profile asks for, and the signed references a Receipt carries back as non-repudiation (open problems 52 and 278).

## The declaration

`src/declaration.rs` declares the settings and the schemes, `as4` and `as4s`, which `Configured` reads; the crate builds with its `declaration` feature alone, as the capability's guide says: [The declaration](https://github.com/xmip-io/xmip-core-transport/blob/main/doc/adding-a-transport.md#the-declaration). The ebMS test service and action, the defaults of `service` and `action`, are declared there too, `declaration::TEST_SERVICE` and `TEST_ACTION`, and the envelope a send writes takes them from there.

| setting | side | default | what it sets |
| --- | --- | --- | --- |
| `party_id` | both | required | this Party's id: a sent message's From, a received one's To |
| `to_party_id` | send | required | the id of the Party posted to |
| `service` | send | the ebMS test service | the ebMS service a User Message is sent under |
| `action` | send | the ebMS test action | the ebMS action a User Message is sent under |
| `timeout` | both | optional | how long a Party stalled mid-message is waited on |

## Verification

The included workflow is manual-only and calls the versioned shared workflow at
`xmip-io/.github@v1`.
