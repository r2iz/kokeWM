// SPDX-License-Identifier: GPL-3.0-or-later
//! What the user sends the policy (`kokectl policy message`, ADR-047): passed on to the host
//! that decides as one event, or refused with why. Nothing is kept for a host that comes later,
//! nothing of a body is logged, and nobody waits for the policy: it answers no message.

use std::collections::VecDeque;

use koke_policy::contract::Event;
use koke_policy::message::{self, InvalidMessage, MOST, PER};
use koke_time::MonoTime;

use super::{HostDecides, State};

/// The first version of the contract with messages.
const VERSION: u32 = 8;

/// Why a message did not go to the policy.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NotSent {
    #[error(transparent)]
    Invalid(#[from] InvalidMessage),
    #[error("{0}, and the message is not kept for later")]
    NoHost(&'static str),
    #[error(
        "the policy process speaks version {0} of the contract: messages need version {VERSION} \
         (update the policy's SDK)"
    )]
    OldHost(u32),
    #[error("{MOST} messages went to the policy in the last second: this one is dropped")]
    TooMany,
}

/// When the latest messages went to the policy.
#[derive(Debug, Default)]
pub(super) struct Messages(VecDeque<MonoTime>);

impl Messages {
    /// Whether one more may go at `now`.
    fn has_room(&mut self, now: MonoTime) -> bool {
        while (self.0.front()).is_some_and(|&at| now.saturating_duration_since(at) >= PER) {
            self.0.pop_front();
        }
        self.0.len() < MOST
    }

    /// One went at `now`.
    fn went(&mut self, now: MonoTime) {
        self.0.push_back(now);
    }
}

impl State {
    /// Passes the message `name`, with `body`, on to the policy. Sent is not handled: the
    /// policy may know no message of the name, or go before it reads this one.
    pub(crate) fn send_policy_message(
        &mut self,
        name: String,
        body: String,
    ) -> Result<(), NotSent> {
        let message = message::check(name, body)?;
        let host = self.policy_host();
        let why = match host.decides {
            HostDecides::Up => None,
            HostDecides::Failover => Some("no policy process answers now"),
            HostDecides::GivenUp => Some("kokeWM gave up on the policy process"),
            HostDecides::Evacuated => Some("the policy is handed over to kokeWM's own"),
        };
        if let Some(why) = why {
            return Err(NotSent::NoHost(why));
        }
        if let Some(version) = host.stage.filter(|&version| version < VERSION) {
            return Err(NotSent::OldHost(version));
        }
        let now = self.policy.now();
        if !self.policy.messages.has_room(now) {
            return Err(NotSent::TooMany);
        }
        if !self.tell_policy_event(Event::Message(message)) {
            let why = "the connection to the policy process broke";
            return Err(NotSent::NoHost(why));
        }
        self.policy.messages.went(now);
        Ok(())
    }
}
