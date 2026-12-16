// SPDX-License-Identifier: GPL-3.0-or-later
//! L3: a group switch's slide on the GPU (feature `gpu-tests`; run through
//! `scripts/check-gpu.sh`): halfway, the window of the group shown before and the one of the
//! group shown now are Wayfire's 20 pixels apart (m4-plan E8), read back by an independent
//! device.

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{Point, Rect, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId, PolicyOutputId, PolicyWindowId,
};
use koke_render::reference::Tolerance;
use smithay::backend::allocator::Fourcc as DrmFourcc;

use crate::app::gpu_tests::assert_matches;
use crate::app::policy::bridge::Effect;
use crate::fx::{EffectKind, TransitionDefaults, TransitionSpec, Trigger};
use crate::testkit::client::ShmContents;
use crate::testkit::gpu_fixture::GpuFixture;
use crate::vk_smithay::testing;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The fixture's output mode (scale 1).
const W: u32 = 160;
const H: u32 = 120;

/// The windows' white buffers.
const WINDOW: (u32, u32) = (64, 48);

fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

/// Two white windows, `a` of group 1 against the output's right edge and `b` of group 2
/// against its left edge (groups at cells (0, 0) and (1, 0)), 36 rows down. The output
/// switches from group 1 to group 2, sliding over 300 ms linearly; the frame halfway shows
/// `a` moved 90 pixels left and `b` 90 pixels in from the right: `a` at columns 6 to 70, `b`
/// at 90 to 154, a gap of 20 between them.
#[test]
fn halfway_through_a_slide_the_groups_are_the_gap_apart() {
    let mut gpu = GpuFixture::new("halfway_through_a_slide_the_groups_are_the_gap_apart");
    let mut client = gpu.fixture().connect().expect("a client");
    let mut toplevels = Vec::new();
    for _ in 0..2 {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        client.commit(toplevel).expect("the initial commit");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::White {
                    width: WINDOW.0 as i32,
                    height: WINDOW.1 as i32,
                },
            )
            .expect("mapped");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        toplevels.push(toplevel);
    }
    let fixture = gpu.fixture();
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    let [a, b] = ids[..] else {
        panic!("two windows");
    };
    let size = Size::new(f64::from(WINDOW.0), f64::from(WINDOW.1)).expect("a size");
    for (id, x) in [(a, f64::from(W - WINDOW.0)), (b, 0.0)] {
        let rect = Rect::new(Point::new(x, 36.0), size).expect("a rect");
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    }
    let output = PolicyOutputId(fixture.output_id().0);
    let groups = (1..=2)
        .map(|n| GroupDecl {
            id: GroupId(n),
            name: format!("{n}"),
            output: None,
            cell: Some(GridCell {
                column: n - 1,
                row: 0,
            }),
        })
        .collect();
    let set = |id, group| Command::SetGroup {
        id: policy_window(id),
        group: Some(GroupId(group)),
    };
    let activate = |group| Command::ActivateGroup {
        output,
        group: GroupId(group),
        transition: None,
    };
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            set(a, 1),
            set(b, 2),
            activate(1),
        ],
        2,
    );
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::GroupSwitch,
        Some(TransitionSpec {
            effect: EffectKind::Slide,
            duration: Duration::from_millis(300),
            curve: Curve::wf_linear(),
            params: None,
        }),
    );
    fixture.state_mut().set_transition_defaults(defaults);
    fixture.state_mut().apply_commands(vec![activate(2)], 2);
    let id = fixture.output_id();
    let start = fixture
        .state_mut()
        .fx_mut()
        .slide_started(id)
        .expect("a slide");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let halfway = start
        .checked_add(Duration::from_millis(150))
        .expect("a time");
    assert!(gpu.present_at(halfway), "a frame is committed");
    let actual = gpu.read_output();
    let expected = testing::image(W, H, DrmFourcc::Xrgb8888, |x, y| {
        let row = (36..84).contains(&y);
        let white = row && ((6..70).contains(&x) || (90..154).contains(&x));
        if white {
            [255, 255, 255, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    assert_matches(
        &mut gpu,
        "slide-halfway",
        &expected,
        &actual,
        Tolerance::Exact,
    );

    for toplevel in toplevels {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
