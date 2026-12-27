// SPDX-License-Identifier: GPL-3.0-or-later
//! The Linux input event codes (linux/input-event-codes.h) of the keys and buttons the tests
//! press. A key's xkb keycode is its code + 8.

/// Escape.
pub const KEY_ESC: u32 = 1;
/// 2.
pub const KEY_2: u32 = 3;
/// 6.
pub const KEY_6: u32 = 7;
/// Tab.
pub const KEY_TAB: u32 = 15;
/// Q.
pub const KEY_Q: u32 = 16;
/// E.
pub const KEY_E: u32 = 18;
/// R.
pub const KEY_R: u32 = 19;
/// P.
pub const KEY_P: u32 = 25;
/// Return.
pub const KEY_ENTER: u32 = 28;
/// The left Control.
pub const KEY_LEFTCTRL: u32 = 29;
/// A.
pub const KEY_A: u32 = 30;
/// F.
pub const KEY_F: u32 = 33;
/// The left Shift.
pub const KEY_LEFTSHIFT: u32 = 42;
/// C.
pub const KEY_C: u32 = 46;
/// B.
pub const KEY_B: u32 = 48;
/// N.
pub const KEY_N: u32 = 49;
/// The left Alt.
pub const KEY_LEFTALT: u32 = 56;
/// Space.
pub const KEY_SPACE: u32 = 57;
/// Caps Lock.
pub const KEY_CAPSLOCK: u32 = 58;
/// F1.
pub const KEY_F1: u32 = 59;
/// F2.
pub const KEY_F2: u32 = 60;
/// F4.
pub const KEY_F4: u32 = 62;
/// F5.
pub const KEY_F5: u32 = 63;
/// Num Lock.
pub const KEY_NUMLOCK: u32 = 69;
/// The keypad's 7.
pub const KEY_KP7: u32 = 71;
/// The keypad's 9.
pub const KEY_KP9: u32 = 73;
/// The keypad's 0.
pub const KEY_KP0: u32 = 82;
/// The right Alt.
pub const KEY_RIGHTALT: u32 = 100;
/// The up arrow.
pub const KEY_UP: u32 = 103;
/// The left arrow.
pub const KEY_LEFT: u32 = 105;
/// The right arrow.
pub const KEY_RIGHT: u32 = 106;
/// The down arrow.
pub const KEY_DOWN: u32 = 108;
/// Delete.
pub const KEY_DELETE: u32 = 111;
/// The left Super (Meta, Logo).
pub const KEY_LEFTMETA: u32 = 125;
/// The left button.
pub const BTN_LEFT: u32 = 0x110;
/// The right button.
pub const BTN_RIGHT: u32 = 0x111;
/// The middle mouse button.
pub const BTN_MIDDLE: u32 = 0x112;
/// The first button of a pen.
pub const BTN_STYLUS: u32 = 0x14b;
/// The second button of a pen.
pub const BTN_STYLUS2: u32 = 0x14c;
