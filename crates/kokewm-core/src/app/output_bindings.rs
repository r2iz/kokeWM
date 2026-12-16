// SPDX-License-Identifier: GPL-3.0-or-later
//! The `wl_output` objects clients bound of each output, as the bind hook saw them
//! (`kokectl debug frames`' `wl_outputs`; judgment-log 146.3): how many a client holds now,
//! not how many it ever bound, so a count that keeps growing tells of a client that binds
//! without releasing.
//!
//! Smithay tells no `wl_output`'s end, so each bind is kept as a weak handle and the live ones
//! are counted when asked; the ended ones of an output are let go at its next bind (until
//! then they stay, uncounted). No bind is missed: every backend puts an output in the outputs
//! table before any client can bind its global (the TTY makes a head's global once the head's
//! output is there; headless and nested make both at start-up, before any client is
//! dispatched), so every bind of it finds it.

use std::collections::BTreeMap;

use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{Resource, Weak};

use crate::input::OutputId;

/// The `wl_output`s bound of each output (see the module documentation).
#[derive(Debug, Default)]
pub(crate) struct OutputBindings {
    /// Each output's binds; those that ended are let go at its next bind.
    by_output: BTreeMap<OutputId, Vec<Weak<WlOutput>>>,
}

impl OutputBindings {
    /// A client bound `wl_output` of output `id`.
    pub(crate) fn bound(&mut self, id: OutputId, wl_output: &WlOutput) {
        let binds = self.by_output.entry(id).or_default();
        binds.retain(Weak::is_alive);
        binds.push(wl_output.downgrade());
    }

    /// How many `wl_output`s of output `id` clients hold now.
    pub(crate) fn live(&self, id: OutputId) -> u64 {
        self.by_output.get(&id).map_or(0, |binds| {
            binds.iter().filter(|bind| bind.is_alive()).count() as u64
        })
    }

    /// Output `id` went: its binds are no longer counted.
    pub(crate) fn output_gone(&mut self, id: OutputId) {
        self.by_output.remove(&id);
    }

    /// Whether binds of output `id` are kept.
    #[cfg(all(test, feature = "testkit"))]
    fn knows(&self, id: OutputId) -> bool {
        self.by_output.contains_key(&id)
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use crate::testkit::fixture::Fixture;

    /// A `wl_output` counts while its client holds it: one of each output after a client
    /// binds the globals, one more for a second bind of one output, one less once the client
    /// releases it (while it stays), none once the client goes. An output unplugged counts
    /// none, though its client still holds the `wl_output`, and its binds are let go.
    #[test]
    fn a_wl_output_is_counted_while_it_lives() {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let ids = fixture.output_ids();
        let live = |fixture: &Fixture| -> Vec<u64> {
            ids.iter()
                .map(|&id| fixture.state().output_bindings.live(id))
                .collect()
        };
        let mut client = fixture.connect().expect("a client");
        assert_eq!(live(&fixture), [1, 1], "bound at the connect");

        let again = client.bind_output_again(0).expect("a second bind");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(live(&fixture), [2, 1]);
        client.release_output(again).expect("released");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(live(&fixture), [1, 1], "released while its client stays");
        client.bind_output_again(0).expect("a third bind");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(live(&fixture), [2, 1]);
        fixture.disconnect(client).expect("disconnected");
        assert_eq!(live(&fixture), [0, 0], "its client went");

        let mut client = fixture.connect().expect("a client");
        assert_eq!(live(&fixture), [1, 1]);
        fixture.remove_output(ids[1]);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let bindings = &fixture.state().output_bindings;
        assert_eq!(
            (bindings.live(ids[0]), bindings.live(ids[1])),
            (1, 0),
            "the client still holds the unplugged output's wl_output"
        );
        assert!(!bindings.knows(ids[1]), "its binds are let go");
    }
}
