// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's loop-free intermediate form, KIR1 (m7-plan 4.3; ADR-032 decisions 4, 14, 15):
//! read it, check it against what the caller expects, bound it by a weighted cost, and solve
//! it in a fixed time with a safe match loop.
//!
//! The policy's C# records effects, simulations and overview modes as KIR1 (the SDK's
//! `IrBuilder`); kokeWM never trusts it: [`Program::check`] takes the bytes and an
//! [`Interface`] (the inputs, slots and entries the caller will use) and refuses anything
//! else. A checked [`Program`]'s entries run with a [`Solver`]. Each op weighs its worst
//! measured time in units of about one add (`docs/research/evidence/m7-e0/`), so that an
//! entry's cap (the caller's: 4,096 units for an effect, 8,192 for an event entry or an
//! overview frame) bounds its time. [`CaseTable`] checks a
//! declaration's atom cases. This crate knows nothing of the contract: the caller maps the
//! contract's symbols to inputs and its outputs or state to slots.
//!
//! # KIR1
//!
//! Little-endian. `"KIR1"`; u16 slot count, one type byte per slot (0 f64, 1 i32, 2 bool);
//! u16 input count (inputs are f64); u32 constant count, one i64 per constant (its bits:
//! read as the type of the instruction that names it); u16 entry count, and per entry: a u8
//! name length (1..=255), the UTF-8 name, a u32 instruction count, and 8 bytes per
//! instruction: op, type, and three u16 operands `a`, `b`, `c`. Fields an op does not read
//! are 0. An entry is straight-line SSA: instruction i's value is register i, and an operand
//! names an earlier one. Loads read the state as it was when the entry started; stores come
//! last, at most one per slot.
//!
//! | code | op | type | operands |
//! |---|---|---|---|
//! | 1 | const | any | `a`: constant |
//! | 2 | load | the slot's | `a`: slot |
//! | 3 | input | f64 | `a`: input |
//! | 4 | store | the slot's | `a`: slot, `b`: value |
//! | 10, 11, 12 | add, sub, mul | f64, i32 | `a`, `b` |
//! | 13 | div | f64; i32 | `a`, `b` (i32: `b` a constant, not 0 or -1) |
//! | 14 | neg | f64, i32 | `a` |
//! | 15 | rem | i32 | `a`, `b` (a constant, not 0 or -1) |
//! | 20, 21 | lt, le | bool | `a`, `b`: both f64 or both i32 (swap for gt, ge) |
//! | 22, 23 | eq, ne | bool | `a`, `b`: of one type |
//! | 30, 31, 32 | and, or, not | bool | bools |
//! | 40 | select | any | `a`: bool, `b` if true, `c` if false |
//! | 50 | sqrt | f64 | `a` |
//! | 51 | hypot | f64 | `a`, `b` |
//! | 52 | abs | f64 | `a` |
//! | 53, 54 | min, max | f64 | `a`, `b` |
//! | 55 | floor | f64 | `a` |
//! | 56, 57, 58, 59 | sin, cos, exp, tan | f64 | `a` |
//! | 60 | atan2 | f64 | `a`: y, `b`: x |
//! | 61, 62 | round_even, round_away | f64 | `a` |
//! | 63 | rem_euclid | f64 | `a`, `b` |
//! | 64 | clamp | f64 | `a`: value, `b`: low, `c`: high |
//! | 70 | i2f | f64 | `a`: i32 |
//!
//! The table, with each instruction's weight, is also data: `data/kir1-ops.txt`, which the C#
//! SDK reads (its `IrBuilder`'s codes and weighted cost) and `tests/ops.rs` holds this crate to.
//!
//! # Meaning (m7-plan 4.3's typed table; `testdata/kir1-semantics.txt` holds its cases)
//!
//! - i32 add, sub, mul and neg wrap (two's complement, C#'s unchecked); div and rem
//!   truncate toward 0 and take a constant divisor other than 0 and -1.
//! - i2f is exact; there is no f64 to i32.
//! - Compares are integer for i32 and IEEE for f64 (with NaN every one is false but `ne`).
//! - A select's value is the taken operand's; the other's value is not looked at.
//! - f64 ops are IEEE and carry NaN, signed zeros and infinities; sqrt is IEEE's, sin, cos,
//!   tan, exp and atan2 glibc's libm (Rust's `f64` methods). hypot is this crate's own
//!   algorithm of IEEE's correctly rounded operations (below 1 ulp, IEEE's special cases, a
//!   NaN result always the positive quiet one), which the C# SDK's `SimulationMath.Hypot`
//!   runs step for step, so both give the same bits.
//! - min and max are .NET's `Math.Min` and `Math.Max` (NaN wins; -0 is below 0); clamp is
//!   `Math.Clamp`'s order without its throw; rem_euclid is `r = a % b; r < 0 ? r + |b| : r`.
//! - round_even is .NET's `Math.Round(x)` (ties to even), round_away
//!   `MidpointRounding.AwayFromZero` (libm's `round`).
//! - Subnormals are flushed to 0 with their sign: every f64 result, and every f64 constant,
//!   input and load as it is read (no unsafe, no MXCSR change). add, sub, mul and div give
//!   these values without letting the FPU make a subnormal (an Intel FPU takes a slow assist
//!   for one; `docs/research/evidence/m7-e0/`).
//! - A watched entry ([`EntrySpec`]) faults instead of storing NaN or an infinity in a watched
//!   slot (every slot by default, or those of [`EntrySpec::watch_slots`]), and then stores
//!   nothing; values that are not stored, or stored in a slot it does not watch, are not
//!   watched.
//!
//! ```
//! use koke_ir::{EntrySpec, Input, Interface, Phase, Program, Slot, Solver, Stores, Ty};
//!
//! // out = time * 2
//! let mut code = b"KIR1".to_vec();
//! code.extend(1u16.to_le_bytes()); // one slot
//! code.push(0); // f64
//! code.extend(1u16.to_le_bytes()); // one input
//! code.extend(1u32.to_le_bytes()); // one constant
//! code.extend(2.0f64.to_bits().to_le_bytes());
//! code.extend(1u16.to_le_bytes()); // one entry
//! code.push(5);
//! code.extend(b"frame");
//! code.extend(4u32.to_le_bytes());
//! // input 0; const 0; mul r0 r1; store slot 0 <- r2
//! for (op, ty, a, b) in [(3u8, 0u8, 0u16, 0u16), (1, 0, 0, 0), (12, 0, 0, 1), (4, 0, 0, 2)] {
//!     code.extend([op, ty]);
//!     code.extend([a, b, 0].iter().flat_map(|v| v.to_le_bytes()));
//! }
//! let interface = Interface::new(
//!     vec![Input::frame("time")],
//!     vec![Slot::new("out", Ty::F64)],
//!     vec![EntrySpec::new("frame", Phase::Frame, Stores::EverySlot, 4096)],
//! )
//! .unwrap();
//! let program = Program::check(&code, &interface).unwrap();
//! let frame = program.entry("frame").unwrap();
//! let mut out = program.new_state();
//! Solver::default().run(&program, frame, &mut out, &[0.25]).unwrap();
//! assert_eq!(out, [0.5]);
//! ```
#![warn(missing_docs)]

mod cases;
mod check;
mod cost;
mod error;
mod format;
mod hypot;
mod interface;
mod math;
mod op;
mod solve;
mod ty;

pub use cases::{CaseError, CaseTable};
pub use check::{Entry, Program};
pub use error::{IrError, Problem};
pub use interface::{EntrySpec, Input, Interface, Phase, Slot, Stores};
pub use solve::{Fault, Solver};
pub use ty::Ty;
