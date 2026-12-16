// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the copy's default tier's condition on an overview mode (m7-plan 4.8; J-6684): its
//! frame evaluated at kokeWM's fixed times and states over a reference world is finite and
//! every corner of every node projects (`w > ε`); a node that shows its back is no fault.

use std::rc::Rc;

use super::super::check::{DeclaredMode, ENTRY};
use super::super::mode::{Input, ProgramParts, Source, Symbol, View};
use super::super::sound::{Unsound, sound};
use super::{Config, Out, checked, parts, program, template};
use crate::fx::declared::kir::Kir;

/// A node over the whole output whose homography's last row is `w` (its other entries the
/// unit square onto a 1000x500 output), tint 1, 1, depth 0, reading `inputs`.
fn mode_with_w(
    source: Source,
    for_each: bool,
    inputs: Vec<Input>,
    w: [Out; 3],
) -> Rc<DeclaredMode> {
    use Out::Const;
    let frame = program(
        inputs,
        &[
            Const(1000.0),
            Const(0.0),
            Const(0.0),
            Const(0.0),
            Const(500.0),
            Const(0.0),
            w[0],
            w[1],
            w[2],
            Const(1.0),
            Const(1.0),
            Const(0.0),
        ],
    );
    checked(parts(source, vec![template(View::Group, for_each)], frame))
}

fn plain() -> [Out; 3] {
    [Out::Const(0.0), Out::Const(0.0), Out::Const(1.0)]
}

/// A mode whose frame is finite and projects everywhere holds the condition, for each source.
#[test]
fn a_sound_mode_holds_the_condition() {
    for source in [
        Source::GroupGrid,
        Source::GroupRow,
        Source::OutputWindows,
        Source::ShownOutputWindows,
    ] {
        for for_each in [false, true] {
            let mode = mode_with_w(source, for_each, Vec::new(), plain());
            assert_eq!(
                sound(&mode, &Config::default()),
                Ok(()),
                "{source:?}, for each: {for_each}"
            );
        }
    }
}

/// A node that is not finite at one of the fixed states (here: NaN) does not hold it.
#[test]
fn a_frame_that_is_not_finite_does_not_hold_it() {
    let mode = mode_with_w(
        Source::GroupRow,
        true,
        Vec::new(),
        [Out::Const(0.0), Out::Const(0.0), Out::Const(f64::NAN)],
    );
    assert!(
        matches!(
            sound(&mode, &Config::default()),
            Err(Unsound::NotFinite { template: 0, .. })
        ),
        "{:?}",
        sound(&mode, &Config::default())
    );
}

/// A node whose corner falls on the near plane at a fixed state does not hold it: here w is
/// OPEN, 0 when the mode is closed (the first fixed state).
#[test]
fn a_corner_on_the_near_plane_does_not_hold_it() {
    let mode = mode_with_w(
        Source::GroupGrid,
        true,
        vec![Input::Symbol(Symbol::Open)],
        [Out::Const(0.0), Out::Const(0.0), Out::In(0)],
    );
    assert!(
        matches!(
            sound(&mode, &Config::default()),
            Err(Unsound::NearPlane { template: 0, .. })
        ),
        "{:?}",
        sound(&mode, &Config::default())
    );
}

/// A fault at a later fixed state counts too: here w is 1 − CHOICE, at or below 0 once an item
/// past the first is chosen (the first fixed states choose item 0).
#[test]
fn a_fault_at_any_fixed_state_counts() {
    let mut kir = Kir::new(12, 1);
    let choice = kir.input(0);
    let one = kir.constant(1.0);
    let w = kir.sub(one, choice);
    let mut outs: Vec<u16> = [1000.0, 0.0, 0.0, 0.0, 500.0, 0.0, 0.0, 0.0]
        .into_iter()
        .map(|v| kir.constant(v))
        .collect();
    outs.push(w);
    outs.extend([1.0, 1.0, 0.0].into_iter().map(|v| kir.constant(v)));
    for (slot, reg) in outs.into_iter().enumerate() {
        kir.store(u16::try_from(slot).expect("a slot"), reg);
    }
    let frame = ProgramParts {
        code: kir.bytes(ENTRY),
        inputs: vec![Input::Symbol(Symbol::Choice)],
    };
    let mode = checked(parts(
        Source::OutputWindows,
        vec![template(View::Group, true)],
        frame,
    ));
    assert!(
        matches!(
            sound(&mode, &Config::default()),
            Err(Unsound::NearPlane { .. })
        ),
        "{:?}",
        sound(&mode, &Config::default())
    );
}

/// A node that shows its back (a cube's far face) is not drawn, and is no fault: the condition
/// asks for a finite frame that projects, not for every node to face the viewer.
#[test]
fn a_node_that_shows_its_back_holds_it() {
    use Out::Const;
    let frame = program(
        Vec::new(),
        &[
            Const(-1000.0),
            Const(0.0),
            Const(1000.0),
            Const(0.0),
            Const(500.0),
            Const(0.0),
            Const(0.0),
            Const(0.0),
            Const(1.0),
            Const(1.0),
            Const(1.0),
            Const(0.0),
        ],
    );
    let mode = checked(parts(
        Source::GroupRow,
        vec![template(View::Group, true)],
        frame,
    ));
    assert_eq!(sound(&mode, &Config::default()), Ok(()));
}

/// CX10-3: the driven values on their way count. A mode value heads for 1 − 0.9 × OPEN (1
/// closed, 0.1 open: at rest it projects at every fixed state) on an underdamped spring and is
/// the node's w: from the closed state to the open one it overshoots below 0 on its way, which
/// the condition finds (each fixed state is reached from the closed one and from the open one,
/// not from a scene that starts at it at rest).
#[test]
fn a_driven_value_s_overshoot_on_its_way_does_not_hold_it() {
    use super::super::mode::ValueParts;
    use koke_ui::animate::Precision;
    use koke_ui::{Animation, SpringSpec};
    let mut kir = Kir::new(1, 1);
    let open = kir.input(0);
    let one = kir.constant(1.0);
    let k = kir.constant(0.9);
    let scaled = kir.mul(k, open);
    let w = kir.sub(one, scaled);
    kir.store(0, w);
    let target = ProgramParts {
        code: kir.bytes(super::super::check::TARGET_ENTRY),
        inputs: vec![Input::Symbol(Symbol::Open)],
    };
    use Out::{Const, In};
    let frame = program(
        vec![Input::Value(0)],
        &[
            Const(1000.0),
            Const(0.0),
            Const(0.0),
            Const(0.0),
            Const(500.0),
            Const(0.0),
            Const(0.0),
            Const(0.0),
            In(0),
            Const(1.0),
            Const(1.0),
            Const(0.0),
        ],
    );
    let mut mode = parts(Source::GroupRow, vec![template(View::Group, false)], frame);
    mode.mode_values.push(ValueParts {
        target,
        animation: Animation::Spring(SpringSpec {
            response: 0.5,
            damping_fraction: 0.1,
        }),
        precision: Precision::Px,
    });
    let mode = checked(mode);
    assert!(
        matches!(
            sound(&mode, &Config::default()),
            Err(Unsound::NearPlane { .. })
        ),
        "{:?}",
        sound(&mode, &Config::default())
    );
}
