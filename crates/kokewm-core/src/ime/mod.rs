// SPDX-License-Identifier: GPL-3.0-or-later
//! Input methods, without Wayland (m2-plan 3.3, 4.8): the [`relay::Relay`] between the text
//! inputs of the focused client and the one input method of the seat, the checked
//! [`text`] they exchange, and where the candidate popup goes
//! ([`placement::place_ime_popup`]).
//!
//! The protocol shells (text-input-v3, input-method-v2) feed the relay and carry out what
//! it says; `app::ime` connects them with the keyboard (the key routing is `input`'s).

pub(crate) mod placement;
pub(crate) mod relay;
pub(crate) mod text;
