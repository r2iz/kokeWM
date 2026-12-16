// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's built-in FloatingPolicy as a subject, called in this process as kokeWM calls it.

use std::time::Instant;

use koke_policy::contract::{Answer, Command, Event, Request, World};
use koke_policy::{FloatingPolicy, Policy};

use crate::runner::{Answered, Subject};

/// FloatingPolicy outlives the sessions of another policy in kokeWM, so a session that starts
/// after the first is a handover to it; its opening is the bindings it declares.
#[derive(Default)]
pub(crate) struct Floating {
    policy: FloatingPolicy,
    sessions: u32,
}

impl Subject for Floating {
    fn connect(&mut self, _world: &World, _version: u32) -> Vec<Command> {
        if self.sessions > 0 {
            self.policy.handover();
        }
        self.sessions += 1;
        vec![Command::SetBindings(FloatingPolicy::bindings())]
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "how long the policy takes to answer is wall time; it takes no clock"
    )]
    fn request(&mut self, world: &World, request: &Request) -> Answered {
        let started = Instant::now();
        let reply = self.policy.decide(world, request);
        Answered {
            answer: Answer {
                seq: request.seq,
                reply,
                along: Vec::new(),
            },
            took: started.elapsed(),
            commands: Vec::new(),
        }
    }

    fn notify(&mut self, world: &World, event: &Event) -> Vec<Command> {
        self.policy.notify(world, event)
    }

    fn disconnect(&mut self) {}
}
