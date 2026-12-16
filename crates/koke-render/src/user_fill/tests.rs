// SPDX-License-Identifier: GPL-3.0-or-later
use std::cell::Cell;
use std::rc::Rc;

use koke_geom::{Buffer, Size};

use super::{
    FillTarget, FillVerdict, PendingFills, UserFillDraw, UserFillPush, fill_pass, verdict,
};
use crate::ops::UserValues;
use crate::plan::{PipelineKind, Push, Source};
use crate::user_budget::{UserBudget, UserBudgetLimits, UserShaderCost};
use crate::user_lookup::UserDrawKey;
use crate::validated_spirv::UserVertex;

fn key(n: u8) -> UserDrawKey {
    UserDrawKey {
        shader: [n; 32],
        vertex: UserVertex::Plane,
    }
}

fn draw(n: u8, w: f32, h: f32) -> UserFillDraw {
    UserFillDraw {
        pipeline: key(n),
        size: [w, h, w / 2.0, h / 2.0],
        time: 1.5,
        scale: 2.0,
        state: 0b101,
        values: UserValues::packed(&[0.25, 0.5], &[], UserVertex::Plane).unwrap(),
    }
}

fn size(w: i32, h: i32) -> Size<i32, Buffer> {
    Size::new(w, h).unwrap()
}

fn f32_at(bytes: &[u8], offset: usize) -> f32 {
    f32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

/// ABI v1's block of a UI fill (freeze table 1.5): 256 bytes; `Plane` at 0 (the corners over
/// the node's physical size in the target, the drawn rectangle in logical px), `koke_size` at
/// 80, `koke_tsx` at 96 (time, scale, 0, 0), `koke_state` at 112 (version 1, bits, 0, 0),
/// `p[4]` at 128 (missing values 0), and 192–255 zero.
#[test]
fn the_block_is_abi_v1s_ui_fill_block() {
    let push = UserFillPush::new(&draw(1, 32.0, 16.0), size(64, 16)).unwrap();
    let bytes = push.bytes();
    assert_eq!(bytes.len(), 256);
    // The top-left corner, then the top-right one at half the target's width.
    assert_eq!([f32_at(&bytes, 0), f32_at(&bytes, 4)], [-1.0, -1.0]);
    assert_eq!([f32_at(&bytes, 16), f32_at(&bytes, 20)], [0.0, -1.0]);
    assert_eq!([f32_at(&bytes, 48), f32_at(&bytes, 52)], [0.0, 1.0]);
    assert_eq!(f32_at(&bytes, 60), 1.0, "w");
    let drawn: Vec<f32> = (0..4).map(|i| f32_at(&bytes, 64 + 4 * i)).collect();
    assert_eq!(drawn, [0.0, 0.0, 16.0, 8.0]);
    let size: Vec<f32> = (0..4).map(|i| f32_at(&bytes, 80 + 4 * i)).collect();
    assert_eq!(size, [32.0, 16.0, 16.0, 8.0]);
    let tsx: Vec<f32> = (0..4).map(|i| f32_at(&bytes, 96 + 4 * i)).collect();
    assert_eq!(tsx, [1.5, 2.0, 0.0, 0.0]);
    let state: Vec<u32> = (0..4).map(|i| u32_at(&bytes, 112 + 4 * i)).collect();
    assert_eq!(state, [1, 0b101, 0, 0]);
    assert_eq!([f32_at(&bytes, 128), f32_at(&bytes, 132)], [0.25, 0.5]);
    assert!(bytes[136..].iter().all(|b| *b == 0));
}

/// A fill's pass clears its target and draws its user pipeline over the node's physical
/// size (cut to the target), binding 1 as given, binding 0 never.
#[test]
fn a_fill_pass_clears_and_draws_over_the_nodes_size() {
    let pass = fill_pass(&draw(3, 20.0, 10.5), size(32, 32), Source::Blank).unwrap();
    assert_eq!(pass.load, koke_gpu::Load::Clear([0.0; 4]));
    assert_eq!((pass.area.width(), pass.area.height()), (32, 32));
    let [only] = pass.draws.as_slice() else {
        panic!("one draw");
    };
    assert_eq!(only.pipeline, PipelineKind::User(key(3)));
    assert_eq!((only.scissor.width(), only.scissor.height()), (20, 11));
    assert!(matches!(only.push, Push::UserFill(_)));
    assert_eq!((only.source, only.second), (None, Some(Source::Blank)));
    assert!(fill_pass(&draw(3, 0.0, 10.0), size(32, 32), Source::Blank).is_none());
}

const COST: UserShaderCost = UserShaderCost {
    instructions: 10,
    samples: 0,
};

fn ready(key: &UserDrawKey) -> Option<UserShaderCost> {
    (key.shader[0] != 0).then_some(COST)
}

/// A fill draws within its frame's budget; past it, or without a ready pipeline, it keeps a
/// filled target's content and clears one that never had any.
#[test]
fn a_fill_draws_within_the_budget_else_keeps_or_clears() {
    let limits = UserBudgetLimits {
        draws: 1,
        ..UserBudgetLimits::PRODUCT
    };
    let mut budget = UserBudget::with_limits(1_000_000, limits);
    assert_eq!(
        verdict(&draw(1, 8.0, 8.0), false, &mut budget, &ready),
        FillVerdict::Draw
    );
    assert_eq!(
        verdict(&draw(1, 8.0, 8.0), true, &mut budget, &ready),
        FillVerdict::Keep
    );
    assert_eq!(
        verdict(&draw(1, 8.0, 8.0), false, &mut budget, &ready),
        FillVerdict::Clear
    );
    let mut budget = UserBudget::new(1_000_000);
    assert_eq!(
        verdict(&draw(0, 8.0, 8.0), true, &mut budget, &ready),
        FillVerdict::Keep,
        "no pipeline"
    );
    assert_eq!(budget.draws(), 0);
}

#[derive(Clone, Debug)]
struct Target {
    id: u32,
    filled: Rc<Cell<bool>>,
}

impl Target {
    fn new(id: u32) -> Self {
        Self {
            id,
            filled: Rc::new(Cell::new(false)),
        }
    }
}

impl FillTarget for Target {
    fn same(&self, other: &Self) -> bool {
        self.id == other.id
    }
    fn has_contents(&self) -> bool {
        self.filled.get()
    }
    fn filled(&self) {
        self.filled.set(true);
    }
}

/// The queued fills of many nodes share one shader within the budget: the first 8 draw in a
/// frame, the rest are cleared (no content yet) and stay queued; the next frame draws them
/// (the first generation, or a rebuild after a device loss, spread over frames).
#[test]
fn queued_fills_past_the_budget_wait_for_the_next_frame() {
    let mut fills = PendingFills::default();
    let targets: Vec<Target> = (0..10).map(Target::new).collect();
    for target in &targets {
        fills.queue(target, draw(1, 16.0, 16.0));
    }
    let mut budget = UserBudget::new(1_000_000);
    fills.admit(&mut budget, &ready);
    assert_eq!(fills.recorded().count(), 10, "8 drawn, 2 cleared");
    assert_eq!(
        fills
            .recorded()
            .filter(|f| f.verdict == FillVerdict::Draw)
            .count(),
        8
    );
    fills.settle(true);
    assert!(targets.iter().all(|t| t.filled.get()));
    assert!(!fills.is_pending(&targets[0]));
    assert!(fills.is_pending(&targets[8]) && fills.is_pending(&targets[9]));

    let mut budget = UserBudget::new(1_000_000);
    fills.admit(&mut budget, &ready);
    assert_eq!(fills.recorded().count(), 2);
    fills.settle(true);
    assert!(fills.is_empty());
}

/// A queued fill replaces the one queued before it for the same target; one a submission did
/// not take stays queued, its target unfilled.
#[test]
fn a_queued_fill_replaces_the_earlier_and_survives_a_refused_submission() {
    let mut fills = PendingFills::default();
    let target = Target::new(1);
    fills.queue(&target, draw(1, 8.0, 8.0));
    fills.queue(&target, draw(2, 8.0, 8.0));
    let mut budget = UserBudget::new(1_000_000);
    fills.admit(&mut budget, &ready);
    let recorded: Vec<_> = fills.recorded().map(|f| f.draw.pipeline).collect();
    assert_eq!(recorded, [key(2)]);
    fills.settle(false);
    assert!(fills.is_pending(&target) && !target.filled.get());
    assert_eq!(fills.recorded().count(), 0, "undecided again");
    assert!(fills.cancel(&target));
    assert!(!fills.cancel(&target));
}

/// J-7431: a frame decided a queued fill and failed before its submission settled; a
/// submission without a frame undecides it before it settles, so the fill stays queued and its
/// target unfilled.
#[test]
fn a_fill_a_failed_frame_decided_survives_a_submission_without_a_frame() {
    let mut fills = PendingFills::default();
    let target = Target::new(1);
    fills.queue(&target, draw(1, 8.0, 8.0));
    let mut budget = UserBudget::new(1_000_000);
    fills.admit(&mut budget, &ready);
    assert_eq!(fills.recorded().count(), 1, "decided, never settled");
    fills.undecide();
    fills.settle(true);
    assert!(fills.is_pending(&target) && !target.filled.get());
}
