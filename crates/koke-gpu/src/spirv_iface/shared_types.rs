// SPDX-License-Identifier: GPL-3.0-or-later
//! CX2-1 (m7-plan 4.7): types that share one type many times over, 16 levels deep, are
//! refused (malformed, the reason FORM) before their expansion, within a bounded time; a
//! checked module's walks never expand more than `MAX_TYPE_VISITS` types.

use std::time::{Duration, Instant};

use super::{ShaderStage, check, check_pair};
use crate::error::ShaderContractError;
use crate::spirv_bounds::test_asm::{Asm, deco, fragment, op};

/// Members of each level's struct, all of the level below.
const FAN_OUT: u32 = 4;
/// Levels of structs over the scalar.
const LEVELS: u32 = 16;
/// Far more than a refusal takes; a walk that expands the tree takes hours.
const QUICK: Duration = Duration::from_secs(2);

/// Declares `LEVELS` structs, each of `FAN_OUT` members of the one below, over a float;
/// `offset(level, member)` places each member. Returns the outermost struct.
fn shared_structs(asm: &mut Asm, float: u32, offset: impl Fn(u32, u32) -> u32) -> u32 {
    let mut below = float;
    for level in 0..LEVELS {
        let members = vec![below; FAN_OUT as usize];
        let id = asm.result(op::TYPE_STRUCT, &[], &members);
        for member in 0..FAN_OUT {
            asm.inst(
                op::MEMBER_DECORATE,
                &[id, member, deco::OFFSET, offset(level, member)],
            );
        }
        below = id;
    }
    below
}

/// A fragment module whose push block is the shared struct.
fn push_block(offset: impl Fn(u32, u32) -> u32) -> Vec<u32> {
    fragment(|asm, float, _| {
        let block = shared_structs(asm, float, offset);
        asm.inst(op::DECORATE, &[block, deco::BLOCK]);
        let ptr = asm.result(op::TYPE_POINTER, &[], &[9, block]);
        vec![asm.result(op::VARIABLE, &[ptr], &[9])]
    })
    .finish_trivial()
}

/// A fragment module with a fragment input of the shared struct at location 0.
fn input() -> Vec<u32> {
    fragment(|asm, float, _| {
        let block = shared_structs(asm, float, |_, _| 0);
        let ptr = asm.result(op::TYPE_POINTER, &[], &[1, block]);
        let var = asm.result(op::VARIABLE, &[ptr], &[1]);
        asm.inst(op::DECORATE, &[var, deco::LOCATION, 0]);
        vec![var]
    })
    .finish_trivial()
}

#[track_caller]
#[expect(
    clippy::disallowed_methods,
    reason = "the test bounds how long a refusal takes; the walk has no Clock to inject"
)]
fn assert_refused_quickly(what: &str, run: impl FnOnce() -> Result<(), ShaderContractError>) {
    let start = Instant::now();
    let result = run();
    let took = start.elapsed();
    assert!(
        matches!(result, Err(ShaderContractError::Malformed(_))),
        "{what}: {result:?}"
    );
    assert!(took < QUICK, "{what} took {took:?}");
}

/// Members that overlap at offset 0 (spirv-val refuses them, but the parent's re-check
/// reads words that only a child vouched for): the offsets never grow, the visits do.
#[test]
fn a_push_block_sharing_one_type_16_levels_deep_is_refused_by_the_visit_cap() {
    let words = push_block(|_, _| 0);
    assert_refused_quickly("check", || check(&words, ShaderStage::Fragment).map(|_| ()));
}

/// Members laid out one after another: the running offset passes 256 bytes within a few
/// levels, long before the tree's size.
#[test]
fn a_push_block_sharing_one_type_laid_out_is_refused_by_the_running_offset() {
    let words = push_block(|level, member| {
        member
            .wrapping_mul(4)
            .wrapping_mul(FAN_OUT.wrapping_pow(level))
    });
    assert_refused_quickly("check", || check(&words, ShaderStage::Fragment).map(|_| ()));
}

/// A fragment input of the shared struct: the walk of its slot (members with their own
/// locations; a yes or no, memoized) passes in linear time, and the walk of its type (the
/// stage pair's comparison) is refused by the visit cap.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test bounds how long a check takes; the walk has no Clock to inject"
)]
fn an_input_sharing_one_type_16_levels_deep_is_refused_by_the_visit_cap() {
    let words = input();
    let start = Instant::now();
    let checked = check(&words, ShaderStage::Fragment);
    assert!(start.elapsed() < QUICK, "check took {:?}", start.elapsed());
    assert!(checked.is_ok(), "{checked:?}");
    let vertex = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/shaders/spv/fullscreen.vert.spv"
    ))
    .expect("the committed vertex stage")
    .as_chunks::<4>()
    .0
    .iter()
    .map(|w| u32::from_le_bytes(*w))
    .collect::<Vec<_>>();
    assert_refused_quickly("check_pair", || check_pair(&vertex, &words));
}
