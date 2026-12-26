// SPDX-License-Identifier: GPL-3.0-or-later
//! The window-management policy contract (ADR-018 draft, m2-plan 3.9–3.12, 4.3): the data
//! kokeWM and a policy exchange, in the same shape as the wire schema
//! `proto/kokewm/policy/v1/policy.proto`, and the [`Policy`] that answers it.
//!
//! The contract carries no kokeWM-internal types and no wire types: kokeWM converts its own
//! ids and geometry at one place (`app::policy::bridge`), and the [`wire`] module converts
//! the prost messages. A policy in another process talks to kokeWM through a [`session`].
//! What kokeWM takes of the policy is checked here: commands and replies ([`check`]), a batch
//! ([`bundle`]), the UI it declares ([`ui`]), its cursors ([`cursor`]), the overlays it shows
//! ([`overlay`]) and the shape of its
//! effects and simulations ([`effect`], [`simulation`]) and the wire form of its shaders
//! ([`shader`]; version 4, whose caps are [`limits`]
//! and whose config paths are [`config_symbols`]), and so is what the user sends the policy
//! ([`message`]).
#![warn(missing_docs)]

pub mod bundle;
pub mod check;
pub mod config_symbols;
pub mod contract;
pub mod cursor;
pub mod declarations;
pub mod delta;
pub mod effect;
mod floating;
pub mod groups;
pub mod limits;
pub mod message;
pub mod overlay;
pub mod overview;
pub mod session;
pub mod shader;
pub mod simulation;
pub mod tier;
pub mod transition;
pub mod ui;
pub mod wire;

pub use floating::{
    CASCADE_STEP, CYCLE_BACKWARD, CYCLE_FORWARD, FloatingPolicy, GROUP_DOWN, GROUP_LEFT,
    GROUP_RIGHT, GROUP_UP, TOGGLE_FULLSCREEN,
};

use contract::{Command, Event, Reply, Request, World};

/// A window-management policy: the built-in floating policy, or a remote policy behind its
/// transport.
pub trait Policy {
    /// Answers `request`, made with `world` as it is now. A policy in another process may
    /// answer late; kokeWM then applies its own answer and drops the late one.
    fn decide(&mut self, world: &World, request: &Request) -> Reply;

    /// Learns of `event`, which `world` already shows, and returns the commands it wants
    /// applied (every one is checked before it is).
    fn notify(&mut self, world: &World, event: &Event) -> Vec<Command>;

    /// Another policy took over from this one, or gave back to it: drops what this policy
    /// keeps of an interaction going on (an Alt+Tab cycle), which the other did not follow.
    fn handover(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::Policy;
    use crate::contract::{
        Command, DecorationMode, Event, ManageHints, ManageReply, OwnerKind, Point, PolicyWindowId,
        Rect, Reply, Request, RequestKind, WindowState, World,
    };

    /// Places every new window at the origin and raises a window that maps.
    struct AtOrigin;

    impl Policy for AtOrigin {
        fn decide(&mut self, _world: &World, request: &Request) -> Reply {
            match request.kind {
                RequestKind::Manage { .. } => Reply::Manage(ManageReply {
                    x: 0.0,
                    y: 0.0,
                    size: None,
                    state: WindowState::Normal,
                    focus: true,
                    decoration: DecorationMode::Client,
                    open: None,
                    group: None,
                    tiled: crate::contract::TiledEdges::NONE,
                }),
                RequestKind::Binding { .. } => Reply::Commands(Vec::new()),
                RequestKind::Activate { .. } => Reply::Allow(true),
                RequestKind::ActivateGroup { .. } => Reply::Allow(false),
                RequestKind::Toplevel(_) => Reply::Allow(true),
            }
        }

        fn notify(&mut self, _world: &World, event: &Event) -> Vec<Command> {
            match event {
                Event::WindowMapped(info) => vec![Command::Raise { id: info.id }],
                _ => Vec::new(),
            }
        }
    }

    fn empty_world() -> World {
        World {
            serial: 1,
            outputs: Vec::new(),
            windows: Vec::new(),
            stack: Vec::new(),
            window_focus: None,
            keyboard_owner_kind: OwnerKind::None,
            pointer: Some(Point { x: 0.0, y: 0.0 }),
            groups: Vec::new(),
        }
    }

    /// A policy is written against the contract alone: a request carries its sequence
    /// number, its budget and what it asks, and the answer is the contract's reply.
    #[test]
    fn a_policy_answers_a_manage_request_with_a_placement() {
        let id = PolicyWindowId {
            index: 3,
            generation: 1,
        };
        let request = Request {
            seq: 7,
            budget_ms: 100,
            kind: RequestKind::Manage {
                id,
                hints: ManageHints {
                    app_id: "foot".into(),
                    title: String::new(),
                    parent: None,
                    size: None,
                    min_size: None,
                    max_size: None,
                    requested: WindowState::Normal,
                    modal: false,
                    toplevel_tag: String::new(),
                    toplevel_description: String::new(),
                },
                pointer: None,
            },
        };

        let reply = AtOrigin.decide(&empty_world(), &request);

        let Reply::Manage(placed) = reply else {
            panic!("a manage request is answered with a placement: {reply:?}");
        };
        assert_eq!((placed.x, placed.y, placed.focus), (0.0, 0.0, true));
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        assert_eq!(
            AtOrigin.notify(&empty_world(), &Event::GeometryTaken { id, rect }),
            Vec::new()
        );
    }
}
