// SPDX-License-Identifier: GPL-3.0-or-later
//! The tests' default package's Wobbly: the C# `Koke.Policy.Defaults` `Wobbly` and its rule as
//! a stage-4 connection sends them (the wire fixture `simulation-default`), checked as
//! koke-policy takes them, and as fx runs it.

use std::path::Path;
use std::sync::Arc;

use koke_policy::contract::{Command, DeclareSimulation, FromPolicy, SimulationRule};
use koke_policy::wire::Decoder;

use crate::app::State;
use crate::app::policy::declarations::simulations::SimulationSet;
use crate::fx::DeclaredSim;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier4/simulation-default.frames"
);

/// The fixture's `DeclareSimulation` and `SetSimulationRules`, as koke-policy takes them.
pub(crate) fn declarations() -> (DeclareSimulation, Vec<SimulationRule>) {
    let mut decoder = Decoder::default();
    decoder.push(&std::fs::read(Path::new(FIXTURE)).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    let (mut declared, mut rules) = (None, None);
    for command in commands {
        match command {
            Command::DeclareSimulation(declare) => {
                declared = Some(
                    koke_policy::simulation::check_declaration(*declare).expect("a declaration"),
                );
            }
            Command::SetSimulationRules(set) => {
                rules = Some(koke_policy::simulation::check_rules(set).expect("its rules"));
            }
            _ => {}
        }
    }
    (
        declared.expect("the Wobbly"),
        rules.expect("the Wobbly's rule"),
    )
}

/// The default package's Wobbly as fx runs it, of `revision`.
pub(crate) fn fx_wobbly(revision: u64) -> DeclaredSim {
    let (declare, _) = declarations();
    let body = declare.body.as_ref().expect("a body");
    super::compile(declare.id, revision, body).expect("fx takes the default Wobbly")
}

/// The default package's Wobbly and its rule as a set (as a stage-4 host's opening batch
/// leaves them).
pub(crate) fn set() -> SimulationSet {
    let (declare, rules) = declarations();
    SimulationSet::of([Arc::new(declare)], rules)
}

impl State {
    /// The policy's declared simulations are the default package's Wobbly and its rule (as a
    /// stage-4 host's opening batch leaves them), and the app follows them.
    pub(crate) fn hold_the_default_wobbly(&mut self) {
        self.policy.declarations_mut().declare_simulations(set());
        self.follow_declared_simulations();
    }
}
