// SPDX-License-Identifier: GPL-3.0-or-later
//! The checker's test shaders: `testdata/*.frag` compiled by `glslc -O0` and
//! `testdata/*.spvasm` assembled by `spirv-as` (`testdata/gen.sh`).

macro_rules! fixture {
    ($file:literal) => {
        words(include_bytes!(concat!("testdata/", $file)))
    };
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect()
}

/// One sample of binding 0, halved.
pub(crate) fn plain() -> Vec<u32> {
    fixture!("plain.frag.spv")
}

/// A sample and a `discard`.
pub(super) fn discard() -> Vec<u32> {
    fixture!("discard.frag.spv")
}

/// An `[[unroll]]` loop of 8 samples, which R2S unrolls.
pub(super) fn unrolled() -> Vec<u32> {
    fixture!("unrolled.frag.spv")
}

/// A UI fill that samples binding 1 only.
pub(super) fn ui_fill() -> Vec<u32> {
    fixture!("ui_fill.frag.spv")
}

/// A window effect that reads ABI v1's whole 256-byte push block.
pub(super) fn abi_v1() -> Vec<u32> {
    fixture!("abi_v1.frag.spv")
}

/// The loops R2S leaves (m7-plan 4.7: P0-2's measured shapes), by name.
pub(super) fn loops() -> Vec<(&'static str, Vec<u32>)> {
    vec![
        ("unmarked", fixture!("loop_unmarked.frag.spv")),
        ("dynamic bound", fixture!("loop_dynamic.frag.spv")),
        (
            "while (true) with a break",
            fixture!("loop_while_break.frag.spv"),
        ),
        ("do-while", fixture!("loop_do_while.frag.spv")),
        (
            "break in [[unroll]]",
            fixture!("loop_unroll_break.frag.spv"),
        ),
        (
            "return in [[unroll]]",
            fixture!("loop_unroll_return.frag.spv"),
        ),
        (
            "continue in [[unroll]]",
            fixture!("loop_unroll_continue.frag.spv"),
        ),
    ]
}

/// A push block of structs sharing one struct, two members a level laid out one after the
/// other, 16 levels deep (CX2-1; spirv-val accepts it).
pub(super) fn shared_16() -> Vec<u32> {
    fixture!("shared_16.spv")
}

/// As [`shared_16`], four members a level all at offset 0 (spirv-val refuses the overlaps).
pub(super) fn shared_16_overlapping() -> Vec<u32> {
    fixture!("shared_16_overlapping.spv")
}
