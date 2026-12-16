// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m6-plan X1): the operation's table: every way it ends, from every phase it can end
//! in, answers the caller exactly once (the caller that went, never), and nothing after
//! that answers again; a picture written for nobody is removed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_dbus::mutter::{
    PickError, PickId, PickKind, PickRequest, PickResult, Picked, ShotArea, ShotError,
};
use koke_dbus::{Reply, ReplyError};

use super::{Abort, Ending, Phase, PictureFacts, ScreenshotOp};

const ABORTS: [Abort; 4] = [
    Abort::Lock,
    Abort::VtLeft,
    Abort::Rebuilt,
    Abort::OutputGone,
];
const AREA: ShotArea = ShotArea {
    x: -5,
    y: 7,
    width: 30,
    height: 40,
};

/// A way an operation can be ended.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    End(Ending),
    /// Its writer wrote the picture.
    Written,
    /// Its writer could not.
    WriteFailed,
    /// The user picked an area.
    PickedArea,
}

/// Every way, in the order a test replays them after the end.
fn every_way() -> Vec<Way> {
    let mut ways = vec![
        Way::End(Ending::Cancelled),
        Way::End(Ending::CallerGone),
        Way::Written,
        Way::WriteFailed,
        Way::PickedArea,
    ];
    ways.extend(ABORTS.map(|a| Way::End(Ending::Aborted(a))));
    ways
}

/// An operation of `kind` brought to `phase`, and its caller's reply.
fn op_at(kind: PickKind, phase: Phase) -> (ScreenshotOp, Reply<PickResult>) {
    let (answer, reply) = Reply::channel();
    let mut op = ScreenshotOp::new(
        PickRequest {
            id: PickId::from_raw(1),
            kind,
        },
        answer,
    );
    if phase != Phase::Waiting {
        assert!(op.opened(), "it opens");
    }
    if phase == Phase::Producing {
        assert!(op.produce(), "it produces");
    }
    assert_eq!(op.phase(), phase);
    (op, reply)
}

/// A new file in `dir`, as the writer writes one.
fn written(dir: &Path, n: usize) -> PathBuf {
    let path = dir.join(format!("Screenshot-{n}.png"));
    std::fs::write(&path, b"png").expect("a file");
    path
}

/// Ends `op` the `way` given; the file the writer wrote, if it wrote one.
fn run(op: &mut ScreenshotOp, way: Way, dir: &Path, n: usize) -> Option<PathBuf> {
    match way {
        Way::End(ending) => {
            op.end(ending);
            None
        }
        Way::Written => {
            let path = written(dir, n);
            op.answer().deliver(Ok(path.clone()), None);
            op.settle();
            Some(path)
        }
        Way::WriteFailed => {
            op.answer()
                .deliver(Err(ShotError("the disk is full".into())), None);
            op.settle();
            None
        }
        Way::PickedArea => {
            op.pick(Picked::Area(AREA));
            op.settle();
            None
        }
    }
}

/// What the caller is answered: `None` for no answer at all.
fn expected(phase: Phase, way: Way, file: Option<&Path>) -> Option<PickResult> {
    match (phase, way) {
        (_, Way::End(Ending::CallerGone)) => None,
        (Phase::Waiting | Phase::Active, Way::End(Ending::Cancelled | Ending::Aborted(_))) => {
            Some(Err(PickError::Cancelled))
        }
        (Phase::Producing, Way::End(Ending::Aborted(why))) => {
            Some(Err(PickError::Failed(why.why().into())))
        }
        (Phase::Producing, Way::Written) => {
            Some(Ok(Picked::Screenshot(file.expect("a file").to_owned())))
        }
        (Phase::Producing, Way::WriteFailed) => {
            Some(Err(PickError::Failed("the disk is full".into())))
        }
        (Phase::Active, Way::PickedArea) => Some(Ok(Picked::Area(AREA))),
        _ => panic!("{way:?} does not end an operation in {phase:?}"),
    }
}

/// The ways that end an operation of `kind` in `phase`.
fn endings(kind: PickKind, phase: Phase) -> Vec<Way> {
    every_way()
        .into_iter()
        .filter(|way| match (phase, way) {
            (Phase::Producing, Way::End(Ending::Cancelled) | Way::PickedArea) => false,
            (Phase::Waiting | Phase::Active, Way::Written | Way::WriteFailed) => false,
            (Phase::Waiting, Way::PickedArea) => false,
            (Phase::Active, Way::PickedArea) => kind == PickKind::Area,
            _ => true,
        })
        .collect()
}

/// m6-plan 4.6 (PR-21): from every phase, every way of ending answers exactly once, with
/// the table's answer (the caller that went: never); after it, no way answers again, and a
/// picture written after it is removed.
#[test]
fn every_way_of_ending_answers_exactly_once() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut n = 0;
    let mut rows = 0;
    for (kind, phase) in [
        (PickKind::Screenshot, Phase::Waiting),
        (PickKind::Screenshot, Phase::Active),
        (PickKind::Area, Phase::Active),
        (PickKind::Screenshot, Phase::Producing),
    ] {
        for way in endings(kind, phase) {
            rows += 1;
            let (mut op, reply) = op_at(kind, phase);
            n += 1;
            let file = run(&mut op, way, dir.path(), n);
            assert_eq!(op.phase(), Phase::Done, "{kind:?} {phase:?} {way:?}");
            assert!(!op.owns_input());
            let want = expected(phase, way, file.as_deref());
            for again in every_way() {
                n += 1;
                if let Some(late) = run(&mut op, again, dir.path(), n) {
                    assert!(
                        !late.exists(),
                        "{phase:?} {way:?}: a picture written after the end is removed"
                    );
                }
                assert_eq!(op.phase(), Phase::Done);
            }
            match want {
                Some(want) => {
                    assert_eq!(
                        reply.wait_blocking(Duration::ZERO),
                        Ok(want),
                        "{kind:?} {phase:?} {way:?}"
                    );
                }
                None => assert_eq!(
                    reply.wait_blocking(Duration::ZERO),
                    Err(ReplyError::Dropped),
                    "{kind:?} {phase:?} {way:?}: no answer"
                ),
            }
            if way == Way::Written {
                assert!(file.expect("the file").exists(), "the answer's file stays");
            }
        }
    }
    assert_eq!(rows, 6 + 6 + 7 + 7, "the table's rows");
}

/// What is no end: a cancel while the picture is made (the input is the clients' again),
/// a pick of another kind or before the operation is active, a picture chosen for an area
/// or a color, and a second opening.
#[test]
fn what_does_not_end_an_operation() {
    let (mut op, reply) = op_at(PickKind::Screenshot, Phase::Producing);
    assert_eq!(op.end(Ending::Cancelled), None);
    assert_eq!(op.phase(), Phase::Producing);

    let (mut op, _) = op_at(PickKind::Screenshot, Phase::Waiting);
    assert!(!op.produce(), "not before it is active");
    assert!(!op.pick(Picked::Area(AREA)));
    assert!(op.owns_input(), "it owns the input while it waits");
    assert!(op.opened());
    assert!(!op.opened(), "once");
    assert!(!op.pick(Picked::Area(AREA)), "a picture, not an area");
    assert!(op.owns_input());

    let (mut op, _) = op_at(PickKind::Area, Phase::Active);
    assert!(!op.produce(), "an area is no picture");
    assert!(!op.pick(Picked::Color([0.0; 3])), "nor a color");
    assert_eq!(op.phase(), Phase::Active);
    drop(reply);
}

/// A caller that stops waiting ends the operation at the next settle, unanswered (in every
/// phase), and the picture its writer finishes afterwards is removed.
#[test]
fn a_caller_that_stops_waiting_ends_it_unanswered() {
    let dir = tempfile::tempdir().expect("a directory");
    for phase in [Phase::Waiting, Phase::Active, Phase::Producing] {
        let (mut op, reply) = op_at(PickKind::Screenshot, phase);
        assert_eq!(op.settle(), None, "nothing happened");
        drop(reply);
        assert_eq!(op.settle(), Some(phase));
        assert_eq!(op.phase(), Phase::Done);
        assert!(op.answer().is_unwanted());
        let late = written(dir.path(), 0);
        op.answer().deliver(Ok(late.clone()), None);
        assert!(!late.exists(), "{phase:?}");
    }
}

/// An area (or a color) picked is the answer at once, and the operation is done at the next
/// settle, as a written picture is: `State` then forgets it and gives the input back
/// (wave 4a audit; a pick that went to `Done` itself was never settled, and every pick after
/// it was busy).
#[test]
fn a_picked_area_is_done_at_the_next_settle() {
    let (mut op, reply) = op_at(PickKind::Area, Phase::Active);
    assert!(op.pick(Picked::Area(AREA)));
    assert_eq!(op.settle(), Some(Phase::Active), "it ends at the settle");
    assert_eq!(op.phase(), Phase::Done);
    assert!(!op.owns_input());
    assert_eq!(op.settle(), None, "once");
    assert_eq!(
        reply.wait_blocking(Duration::ZERO),
        Ok(Ok(Picked::Area(AREA)))
    );
}

/// CP-M6-R R1-3 (J-5068: a color is logged only once it is the answer): an area or a color
/// picked whose caller stopped waiting is not picked (the answer could not be sent), nor is a
/// failure; the operation is done at the next settle all the same, unanswered.
#[test]
fn a_pick_whose_caller_went_is_not_picked() {
    for (kind, picked) in [
        (PickKind::Area, Picked::Area(AREA)),
        (PickKind::Color, Picked::Color([0.25, 0.5, 0.75])),
    ] {
        let (mut op, reply) = op_at(kind, Phase::Active);
        drop(reply);
        assert!(!op.pick(picked), "{kind:?}: not sent");
        assert_eq!(op.settle(), Some(Phase::Active), "{kind:?}: done");
        assert_eq!(op.phase(), Phase::Done);
    }
    let (mut op, reply) = op_at(PickKind::Color, Phase::Active);
    drop(reply);
    assert!(!op.fail("unreadable"), "a failure is not sent either");
    assert_eq!(op.settle(), Some(Phase::Active));
}

/// The writer's picture is the answer once it is written; the operation is done at the
/// next settle.
#[test]
fn the_written_picture_is_the_answer() {
    let dir = tempfile::tempdir().expect("a directory");
    let (mut op, reply) = op_at(PickKind::Screenshot, Phase::Producing);
    let path = written(dir.path(), 0);
    op.answer().deliver(Ok(path.clone()), None);
    assert_eq!(op.phase(), Phase::Producing, "until it settles");
    assert_eq!(op.settle(), Some(Phase::Producing));
    assert_eq!(
        reply.wait_blocking(Duration::ZERO),
        Ok(Ok(Picked::Screenshot(path.clone())))
    );
    assert!(path.exists());
}

/// A writer that ends without its picture (its thread could not start, or panicked) fails
/// the operation once, instead of leaving it made forever; a caller that went first is
/// answered nothing.
#[test]
fn a_writer_that_ends_without_its_picture_fails_it() {
    let (mut op, reply) = op_at(PickKind::Screenshot, Phase::Producing);
    drop(op.answer());
    assert_eq!(op.settle(), Some(Phase::Producing));
    assert!(
        matches!(
            reply.wait_blocking(Duration::ZERO),
            Ok(Err(PickError::Failed(_)))
        ),
        "the caller is told"
    );

    let (mut op, reply) = op_at(PickKind::Screenshot, Phase::Producing);
    let writer = op.answer();
    drop(reply);
    drop(writer);
    assert_eq!(op.settle(), Some(Phase::Producing), "it ends unanswered");
    assert_eq!(op.phase(), Phase::Done);
}

/// m6-s11 2.1: what the writer tells of its picture is the operation's once the picture is
/// the answer, and only then: not for a picture written after an abort answered (or for a
/// caller who went), nor for a failure; `outputs_text` writes the outputs as the log does.
#[test]
fn the_answered_picture_is_told_once_it_is_the_answer() {
    let dir = tempfile::tempdir().expect("a directory");
    let facts = PictureFacts {
        width: 300,
        height: 150,
        scale: 1.5,
        logical: (200, 100),
        outputs: vec![("DP-2".into(), 1.5), ("DP-4".into(), 1.0)],
    };
    assert_eq!(facts.outputs_text(), "DP-2@1.5,DP-4@1");
    let (mut op, reply) = op_at(PickKind::Screenshot, Phase::Producing);
    assert_eq!(op.answered_picture(), None);
    op.answer()
        .deliver(Ok(written(dir.path(), 0)), Some(facts.clone()));
    assert_eq!(op.answered_picture(), Some(facts.clone()));
    assert_eq!(op.settle(), Some(Phase::Producing));
    assert!(matches!(
        reply.wait_blocking(Duration::ZERO),
        Ok(Ok(Picked::Screenshot(_)))
    ));

    let (mut op, _reply) = op_at(PickKind::Screenshot, Phase::Producing);
    let writer = op.answer();
    assert_eq!(op.end(Ending::Aborted(Abort::Lock)), Some(Phase::Producing));
    let late = written(dir.path(), 1);
    writer.deliver(Ok(late.clone()), Some(facts.clone()));
    assert_eq!(op.answered_picture(), None, "the abort answered first");
    assert!(!late.exists());

    let (op, _reply) = op_at(PickKind::Screenshot, Phase::Producing);
    op.answer()
        .deliver(Err(ShotError("the disk is full".into())), Some(facts));
    assert_eq!(op.answered_picture(), None, "a failure");
}
