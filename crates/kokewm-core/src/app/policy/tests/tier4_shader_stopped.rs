// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the shader states with the checking child stopped by hand (m7-plan 4.7, CX3-2; the
//! CP-M7-5 row's 'shader states' lens): kokeWM's own checker (`Checker`, two workers) runs
//! children that stop themselves (`kill -STOP`) until their wall deadline kills them. While
//! they are stopped the host sends commands naming its shaders, the copy is saved twice, the
//! host disconnects, a host connects, the supervisor gives up and a host connects again. No
//! loop call waits for a child, no result reaches a connection other than the one that
//! declared the key, the copy holds no unchecked shader, a child's own failure is kept for
//! its connection only, and nothing is left over once the children are gone.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};

use koke_policy::contract::{Command, DeclarationRefusal, Event, ShaderRejection};

use super::tier4_shaders::{declare, effect_naming, events, key_of, refusals, shader};
use super::{FakePolicy, Hosted};
use crate::app::clock::MonotonicClock;
use crate::app::policy::remote::RemoteLimits;
use crate::app::shaders::checker::Checker;
use crate::app::shaders::declared::{DeclaredShaders, Sizes};
use crate::app::shaders::run_child::{ChildFailed, ChildRun, SpawnedChild};
use crate::app::shaders::state::State as ShaderState;
use crate::testkit::fixture::Fixture;

/// The time since `start` on kokeWM's monotonic clock.
fn since(start: MonoTime) -> Duration {
    MonotonicClock.now().saturating_duration_since(start)
}

/// The children's wall deadline: the product's (`run_child::WALL_DEADLINE`).
const DEADLINE: Duration = crate::app::shaders::run_child::WALL_DEADLINE;
/// How long one loop call may take while a child ends: well under the deadline, so that a call
/// that waits for a stopped child shows.
const PROMPT: Duration = Duration::from_millis(400);
/// How many children of [`Counted`] ended.
static ENDED: AtomicUsize = AtomicUsize::new(0);

/// The checker's children, each counted in [`ENDED`] as it ends, before its answer is told.
struct Counted(SpawnedChild);

impl ChildRun for Counted {
    fn run(&self, request: &[u8]) -> Result<Vec<u8>, ChildFailed> {
        let answer = self.0.run(request);
        ENDED.fetch_add(1, Ordering::SeqCst);
        answer
    }
}

/// What the checker's children run: they stop themselves, then answer what they are sent. Its
/// comment tells them apart in `/proc/<pid>/cmdline` from the children other tests of this
/// process stop (AU-T-6).
const STOPPING: &str = "kill -STOP $$; cat # kokewm-l2-stopped-checker";

/// A host of the fourth stage whose shaders kokeWM's checker checks with children that stop
/// themselves.
fn stopped_hosted() -> Hosted {
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        4,
    );
    hosted
        .fixture
        .state_mut()
        .set_policy_shaders(DeclaredShaders::new(Box::new(|inbox| {
            Box::new(Checker::start(
                Counted(SpawnedChild::shell(STOPPING, DEADLINE)),
                inbox,
            ))
        })));
    hosted
}

/// Runs one loop call, which must not wait for a child: a call that did lasted until a child
/// ended. One during which none ended was held up by the machine alone, however long it took.
#[track_caller]
fn prompt<T>(what: &str, call: impl FnOnce() -> T) -> T {
    let ended = ENDED.load(Ordering::SeqCst);
    let start = MonotonicClock.now();
    let out = call();
    let took = since(start);
    let waited = ENDED.load(Ordering::SeqCst) != ended;
    assert!(
        !waited || took < PROMPT,
        "{what} took {took:?}, until a child ended"
    );
    out
}

/// A new host connects (the one before, if any, is gone).
fn reconnect(hosted: &mut Hosted) {
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut hosted.host, host));
    let _ = hosted.readable();
    prompt("a connection", || hosted.connect(ours));
    let _ = events(hosted);
}

fn copy_writes(hosted: &Hosted) -> u64 {
    let copy = hosted.fixture.state().policy.declared_copy.as_ref();
    copy.expect("a declared copy").counts().writes
}

/// The copy is written a second after the batch before (`writes` in all by then).
fn saved(hosted: &mut Hosted, writes: u64) {
    prompt("the copy's deadline", || hosted.advance(1000));
    let start = MonotonicClock.now();
    while copy_writes(hosted) < writes {
        assert!(since(start) < Duration::from_secs(10), "the copy written");
        std::thread::sleep(Duration::from_millis(5));
        prompt("the copy's poll", || hosted.advance(0));
    }
}

/// The original keys of the shaders in the copy's file.
fn copied(state: &Path) -> Vec<Vec<u8>> {
    let file = state.join("declared").join("shaders.bin");
    let Ok(bytes) = std::fs::read(file) else {
        return Vec::new();
    };
    crate::app::declared_copy::shaders::decode(&bytes)
        .expect("the copy's shaders")
        .into_iter()
        .map(|copy| copy.key.0.to_vec())
        .collect()
}

/// The checker's children of this process that are stopped (state `T`, running [`STOPPING`]).
fn stopped_children() -> Vec<i32> {
    let me = std::process::id().to_string();
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    dir.filter_map(|entry| {
        let pid: i32 = entry.ok()?.file_name().to_str()?.parse().ok()?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // pid (comm) state ppid ...: comm may hold spaces, so read after its last ')'.
        let mut rest = stat.rsplit_once(')')?.1.split_whitespace();
        let (state, ppid) = (rest.next()?, rest.next()?);
        let ours = || {
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            String::from_utf8_lossy(&cmdline).contains(STOPPING)
        };
        (state == "T" && ppid == me && ours()).then_some(pid)
    })
    .collect()
}

/// AU-T-6: a stopped child of this process that the checker did not start (another test's)
/// is not counted as the checker's.
#[test]
fn another_tests_stopped_child_is_not_counted_as_the_checkers() {
    let mut other = std::process::Command::new("/bin/sh")
        .args(["-c", "kill -STOP $$"])
        .spawn()
        .expect("a child");
    let pid = i32::try_from(other.id()).expect("a pid");
    let start = MonotonicClock.now();
    let stopped = loop {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let state = stat.rsplit_once(')').map(|(_, rest)| rest.trim_start());
        if state.is_some_and(|rest| rest.starts_with('T')) || since(start) > Duration::from_secs(5)
        {
            break state.is_some_and(|rest| rest.starts_with('T'));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let counted = stopped_children().contains(&pid);
    other.kill().expect("the child killed");
    other.wait().expect("the child reaped");
    assert!(stopped, "the other child stopped itself");
    assert!(
        !counted,
        "another test's stopped child is not the checker's"
    );
}

#[test]
fn a_stopped_checker_holds_up_no_call_and_answers_only_the_connection_that_declared() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = stopped_hosted();
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let (a, b, c, d, e) = (shader(31), shader(32), shader(33), shader(34), shader(35));

    // The first connection: two children stop on A and B, C waits in the queue.
    let start = MonotonicClock.now();
    for sent in [&a, &b, &c] {
        prompt("a declaration", || declare(&mut hosted, sent.clone()));
    }
    // Checking begins when queued, before the children have necessarily run kill -STOP.
    while stopped_children().len() < 2 {
        assert!(since(start) < DEADLINE, "both checking children stopped");
        std::thread::sleep(Duration::from_millis(5));
    }
    for sent in [&a, &b, &c] {
        let known = hosted.fixture.state().policy_shaders().state(&key_of(sent));
        assert_eq!(known, ShaderState::Checking);
    }
    let never = shader(39);
    prompt("a batch", || {
        hosted.send(vec![
            Command::ResetDeclarations,
            effect_naming(1, &a.key),
            effect_naming(2, &never.key),
        ]);
    });
    let refused = refusals(&events(&mut hosted));
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].reason, Some(DeclarationRefusal::UnknownShader));
    // Two saves of the copy while the children are stopped: no shader in it.
    saved(&mut hosted, 1);
    prompt("a batch", || {
        hosted.send(vec![
            Command::ResetDeclarations,
            effect_naming(1, &c.key),
            effect_naming(2, &b.key),
        ]);
    });
    saved(&mut hosted, 2);
    assert!(copied(state.path()).is_empty(), "no unchecked shader");

    // A disconnect and a next host, which declares A again and D.
    reconnect(&mut hosted);
    for sent in [&a, &d] {
        prompt("a declaration", || declare(&mut hosted, sent.clone()));
    }
    // The supervisor gives up; a host connects again and declares A and E.
    prompt("the give-up", || {
        hosted.fixture.state_mut().policy_given_up()
    });
    reconnect(&mut hosted);
    for sent in [&a, &e] {
        prompt("a declaration", || declare(&mut hosted, sent.clone()));
    }
    assert!(
        !stopped_children().is_empty(),
        "the scene above ran while the children were stopped"
    );

    // The deadlines kill every child; the last connection is told of its own keys alone.
    let start = MonotonicClock.now();
    let mut told = Vec::new();
    loop {
        prompt("a loop's follow", || {
            hosted.fixture.state_mut().follow_policy_shaders();
        });
        told.extend(events(&mut hosted));
        let shaders = hosted.fixture.state().policy_shaders();
        if [&a, &e]
            .iter()
            .all(|s| shaders.state(&key_of(s)) != ShaderState::Checking)
        {
            break;
        }
        assert!(since(start) < 6 * DEADLINE, "the children's deadlines");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut keys: Vec<Vec<u8>> = told
        .iter()
        .map(|event| match event {
            Event::ShaderRejected(r) => {
                assert_eq!(r.reason, ShaderRejection::UnrollBudget);
                r.key.clone()
            }
            other => panic!("only refusals: {other:?}"),
        })
        .collect();
    keys.sort();
    let mut expected = vec![a.key.clone(), e.key.clone()];
    expected.sort();
    assert_eq!(keys, expected, "the last connection's keys, once each");
    for sent in [&b, &c, &d] {
        let state = hosted.fixture.state().policy_shaders().state(&key_of(sent));
        assert_eq!(state, ShaderState::Absent, "not this connection's");
    }

    // Nothing left: no stopped child, no entry but the connection's two refused keys, no
    // result waiting; the copy still holds no shader.
    let start = MonotonicClock.now();
    while !stopped_children().is_empty() {
        assert!(since(start) < 2 * DEADLINE, "every child reaped");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(DEADLINE / 4);
    hosted.fixture.state_mut().follow_policy_shaders();
    assert!(events(&mut hosted).is_empty(), "no late result told");
    assert_eq!(
        hosted.fixture.state().policy_shaders().sizes(),
        Sizes {
            connection: 2,
            declared: 2,
            ..Sizes::default()
        },
        "a child's own failure is not remembered for the session"
    );
    prompt("a batch", || {
        hosted.send(vec![Command::ResetDeclarations, effect_naming(1, &e.key)]);
    });
    saved(&mut hosted, 3);
    assert!(copied(state.path()).is_empty(), "no unchecked shader");

    // A child's own failure is kept for its connection: the next one checks the key again.
    reconnect(&mut hosted);
    prompt("a declaration", || declare(&mut hosted, a.clone()));
    let known = hosted.fixture.state().policy_shaders().state(&key_of(&a));
    assert_eq!(known, ShaderState::Checking, "checked again");
}
