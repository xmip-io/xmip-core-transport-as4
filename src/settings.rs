//! How an AS4 Location is built from what it is configured with: the
//! declaration, [`crate::declaration`], which [`As4Transport`] reads its
//! settings through (ADR-0064, amendments 2026-09-26 and 2026-11-26).

use transport::Configured;
use transport::configured::Keeping;
use transport::error::Result;
use xcore::settings::{Read, Settings};

use crate::{As4Transport, declaration};

impl Configured for As4Transport {
    const SETTINGS: &'static Settings = declaration::SETTINGS;
    const SCHEMES: &'static [&'static str] = declaration::SCHEMES;

    /// The whole address: its scheme says whether TLS guards the endpoint.
    fn own_terms(address: &str) -> &str {
        address
    }

    fn timeout_kept(&mut self) -> Option<&mut dyn transport::configured::TimeoutKept> {
        Some(&mut self.timeout)
    }

    fn configured(address: &str, settings: &Read) -> Result<Self> {
        // Unsigned until the Location's secret supplies the certificate.
        let transport = Self::new(
            address,
            settings.text("party_id"),
            settings.optional_text("to_party_id").unwrap_or_default(),
        );
        Ok(
            match (
                settings.optional_text("service"),
                settings.optional_text("action"),
            ) {
                (Some(service), Some(action)) => transport.under(service, action),
                _ => transport,
            },
        )
    }

    /// The listener [`As4Transport::take_next`] takes from, bound where a
    /// Receive Location listens ([`As4Transport::bind`]), and each caller's
    /// turn on it.
    const KEPT: Option<Keeping<Self>> = Some(Keeping {
        kept: |me| &me.inbound,
        kept_mut: |me| &mut me.inbound,
        bind: Self::bind,
    });

    /// A Receive Location entered in a scheme that asks for TLS answered by
    /// the node's guard ([`As4Transport::guarded`]).
    #[cfg(feature = "tls")]
    fn guarded_by(self, guard: Option<&transport::Guard>) -> Result<Self> {
        Ok(self.guarded(guard))
    }

    /// Each caller's turn on a Receive Location, and an HTTP/2 peer's frames
    /// in a span both ways, counted on `clock`.
    fn timed_by(mut self, clock: &std::sync::Arc<dyn xcore::Clock>) -> Self {
        self.inbound = self.inbound.timed_by(clock);
        self.connections = self.connections.timed_by(clock);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declaration::TEST_SERVICE;
    use xcore::settings::{Applies, given};

    #[test]
    fn as4_declares_its_settings_and_reads_through_them() {
        As4Transport::SETTINGS.assert_sound();
        let given = [
            given("party_id", "Buyer"),
            given("to_party_id", "Seller"),
            given("action", "Submit"),
            given("timeout", "30s"),
        ];
        let sent =
            As4Transport::open("as4://party:8080/msh", Applies::Send, &given).expect("built");
        let endpoint = net::Endpoint::parse_under(&sent.endpoint, &crate::SCHEMES).expect("read");
        assert_eq!(
            (endpoint.secure(), endpoint.address()),
            (false, "party:8080".into())
        );
        let template = sent.template();
        assert_eq!(
            (template.from.as_str(), template.to.as_str()),
            ("Buyer", "Seller")
        );
        assert_eq!(template.service, TEST_SERVICE);
        assert_eq!(template.action, "Submit");
        assert_eq!(sent.timeout, Some(std::time::Duration::from_secs(30)));
        let Err(refused) = As4Transport::open("as4://0.0.0.0:8080/msh", Applies::Receive, &given)
        else {
            panic!("a Receive Location names no Party");
        };
        assert!(refused.message.contains("\"to_party_id\""), "{refused}");
    }
}
