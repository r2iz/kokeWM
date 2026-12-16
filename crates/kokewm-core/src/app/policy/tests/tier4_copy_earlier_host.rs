// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the declared copy while a host before the fourth stage speaks (J-7744; m7-plan 4.8, the
//! copy is what the policy of the fourth stage declared last, never kokeWM's own): such a
//! host's batches (its reset, its rules and its UI, nothing of the fourth stage) change nothing
//! of the copy, through a handover and a handback too; the copy keeps what the last host of the
//! fourth stage left, and the next host of the fourth stage's batches are copied again. M6's
//! copy of the UI is written as before.

use koke_policy::contract::ui::UiSlotKind;
use koke_policy::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, Command, Effect, UiDeclare, UiSlotId,
};

use super::tier4::{copy_writes, next_start_effects, stage3_decoration, whole_default_package};
use super::{FakePolicy, Hosted};
use crate::app::declared_copy::PLACE;
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fixture::Fixture;

/// The batch an M6 SDK's host sends first: a reset, its rules (a built-in zoom) and its UI.
fn stage3_batch() -> Vec<Command> {
    vec![
        Command::ResetDeclarations,
        Command::SetAnimationRules(vec![AnimationRule {
            trigger: AnimationTrigger::Open,
            window_match: None,
            spec: AnimationSpec {
                effect: Effect::Zoom,
                duration_ms: 300,
                curve: None,
                params: None,
                user_effect: None,
            },
        }]),
        Command::UiDeclare(Box::new(UiDeclare {
            slot: UiSlotId(1),
            kind: Some(UiSlotKind::Decoration(stage3_decoration())),
            revision: 1,
        })),
    ]
}

/// A host of `version` on a kokeWM whose declared copy is in `state`.
fn hosted_on(state: &std::path::Path, version: u32) -> Hosted {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().start_last_good(Some(state));
    Hosted::speaking(fixture, RemoteLimits::default(), version)
}

/// The host goes and one of `version` connects in its place.
fn replace_host(hosted: &mut Hosted, version: u32) {
    let conn = hosted.conn;
    hosted.fixture.state_mut().close_policy(conn);
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    hosted.version = version;
    hosted.connect(ours);
}

/// The clock past the copy's second of batching: whether no write of the copy is due nor
/// running then (the copy sends its writes on the loop, so none was sent).
fn nothing_due(hosted: &mut Hosted) -> bool {
    hosted.advance(1000);
    hosted.advance(0);
    hosted.fixture.state().declared_copy_deadline().is_none()
}

/// Waits for the copy's `writes`-th write (the clock moved past its second); whether it came.
fn written(hosted: &mut Hosted, writes: u64) -> bool {
    super::tier4::written(hosted, writes)
}

/// The first start with a host of the third stage: its batch writes no declared copy (no
/// tier of the fourth stage to keep), while M6's copy of the UI holds its decoration.
#[test]
fn a_third_stage_host_writes_no_declared_copy_on_an_empty_state_directory() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = hosted_on(state.path(), 3);
    hosted.send(stage3_batch());
    assert!(nothing_due(&mut hosted), "no write of the declared copy");
    assert_eq!(copy_writes(&hosted), 0);
    let ui = state.path().join("ui").join("last-good.bin");
    for _ in 0..400 {
        if ui.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        hosted.fixture.settle(&mut []).expect("settled");
    }
    assert!(ui.exists(), "M6's copy of the UI written");
    assert!(
        !state.path().join(PLACE.dir).join(PLACE.name).exists(),
        "no declared copy"
    );
}

/// Hosts of stages 4, 3 and 4: the third stage's host's batch, and a handover and handback
/// while it speaks, leave the copy as the first host wrote it (the next kokeWM starts on its
/// effects); the last host's batch is copied.
#[test]
fn a_third_stage_host_leaves_the_copy_as_the_fourth_stage_host_wrote_it() {
    let state = tempfile::tempdir().expect("a state directory");
    let file = state.path().join(PLACE.dir).join(PLACE.name);
    let mut hosted = hosted_on(state.path(), 4);
    hosted.send(whole_default_package());
    assert!(written(&mut hosted, 1), "the first host's tiers written");
    let copied = std::fs::read(&file).expect("the declared copy");
    let first = next_start_effects(state.path());
    assert!(!first.is_empty(), "the default package's effects");

    replace_host(&mut hosted, 3);
    hosted.send(stage3_batch());
    assert!(
        nothing_due(&mut hosted),
        "no write for the third stage's batch"
    );
    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert!(nothing_due(&mut hosted), "no write for its handback");
    assert_eq!(copy_writes(&hosted), 1);
    assert_eq!(std::fs::read(&file).expect("the declared copy"), copied);
    assert_eq!(next_start_effects(state.path()), first);

    replace_host(&mut hosted, 4);
    let mut batch = whole_default_package();
    batch.retain(|command| !matches!(command, Command::DeclareOverview(_)));
    hosted.send(batch);
    assert!(written(&mut hosted, 2), "the last host's tiers written");
    assert_ne!(std::fs::read(&file).expect("the declared copy"), copied);
}
