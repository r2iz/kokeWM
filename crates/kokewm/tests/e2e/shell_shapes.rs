// SPDX-License-Identifier: GPL-3.0-or-later
//! Appendix C's abnormal shapes on the wire of the shell's protocols and of kokewm's IPC
//! (m6-plan F1, 4.4a, 4.7; 付録 C の C-02, C-06, C-07, C-20, C-22, C-23, C-26): each
//! [`Shape`], driven by [`ShapeRig`] from clients of its own beside the bound ones of
//! [`ShellBound`], which must stay bound and told what they were, with the shell's census
//! back where it was.
//!
//! The policy's side of three of them (malformed declaration diffs, NaN and infinities in
//! declarations, 4.11's total budget of the UI) has no e2e path in a session with the C# host,
//! whose SDK checks what it declares before it sends it: it is the L0 and L2 tests'
//! ([`Shape::also_in`]).

use std::time::Duration;

use koke_ipc::event::Event;
use koke_ipc::{ErrorCode, Received, Request, Response, StreamError, SubscriberLimits};
use kokewm_core::testkit::client::{
    ClientOutputManager, ClientTaskbar, ClientWorkspaces, OutputManagementEvent, OutputPowerEvent,
    POWER_ON, TaskbarEvent, TestClient, WORKSPACE_ACTIVE,
};

use crate::deadline::poll;
use crate::input_client::InputClient;
use crate::kokewm::Kokewm;
use crate::nested_policy::WINDOW;
use crate::shell_bound::{ShellBound, Told};
use crate::shell_edges::{expect_counts, shell_counts};
use crate::shell_ipc::Ipc;

/// How long kokewm may take to tell a shape's clients.
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);
/// The app_id changes of the partial write, each of one loop iteration, and the length of the
/// app_ids: about 2000 lines of some 300 bytes, more than a socket takes, less than a
/// subscriber's queue of events holds (1 MiB) before it lags.
const APP_ID_CHANGES: usize = 2000;
const APP_ID_LENGTH: usize = 240;
/// How often the partial write lets the bound clients read.
const SETTLE_EVERY: usize = 50;

/// An abnormal shape of appendix C's.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// One client binds each manager twice: each is told the same, apart (4.4a).
    SeveralManagers,
    /// A client ends every object it holds while it stays connected: the handles destroyed,
    /// the managers stopped, the heads and modes released, the controls destroyed; the census
    /// is back before it goes (4.4a).
    EndAndRelease,
    /// A client goes in the middle of its requests: a configuration made and not applied, a
    /// workspace activated and not committed, a power control (C-22).
    DisconnectMidway,
    /// One commit activates a workspace of each output: one `done` (C-06).
    MultiOutputCommit,
    /// A head enabled twice in a configuration is the protocol error of that client alone;
    /// lines that are no request are `bad_request` (C-07, C-20).
    MalformedRequests,
    /// A scale that is no finite number, in a configuration (as wl_fixed takes it) and in a
    /// kokectl line (JSON has none): never applied, `bad_request` (C-20).
    NonFinite,
    /// The subscribers' cap: the one past it is refused, and those that go give their places
    /// back (C-23's subscribers' row, 3 の 43).
    TotalBudget,
    /// A subscriber that does not read while events come: kokewm holds what the socket did not
    /// take, and the stream it reads late is whole (C-26).
    PartialWrite,
}

impl Shape {
    /// Every shape of F1's row that has a path in the shell's protocols or the IPC.
    pub(crate) const ALL: [Self; 8] = [
        Self::SeveralManagers,
        Self::EndAndRelease,
        Self::DisconnectMidway,
        Self::MultiOutputCommit,
        Self::MalformedRequests,
        Self::NonFinite,
        Self::TotalBudget,
        Self::PartialWrite,
    ];

    /// The tests (files of the repository) that hold the shape's policy side, which has no e2e
    /// path.
    pub(crate) fn also_in(self) -> &'static [&'static str] {
        match self {
            Self::MalformedRequests | Self::NonFinite => &[
                "crates/koke-policy/tests/tier3_fixtures.rs",
                "crates/koke-policy/src/ui/check.rs",
            ],
            Self::TotalBudget => &[
                "crates/kokewm-core/src/app/ui/budget.rs",
                "crates/koke-ipc/src/subscribers.rs",
            ],
            Self::PartialWrite => &["crates/koke-ipc/src/subscriber_queue.rs"],
            Self::SeveralManagers
            | Self::EndAndRelease
            | Self::DisconnectMidway
            | Self::MultiOutputCommit => &[],
        }
    }
}

/// The driver of the shapes on a kokewm whose policy declared its workspaces.
pub(crate) struct ShapeRig<'a> {
    kokewm: &'a Kokewm,
    ipc: &'a Ipc,
}

impl<'a> ShapeRig<'a> {
    pub(crate) fn new(kokewm: &'a Kokewm, ipc: &'a Ipc) -> Self {
        Self { kokewm, ipc }
    }

    /// Drives `shape`; after it the clients of `bound` are told what they were told before,
    /// and the shell's census counts what it counted.
    ///
    /// # Panics
    /// If the shape or its checks fail.
    pub(crate) fn run(&self, shape: Shape, bound: &mut ShellBound) {
        let before = bound
            .settle()
            .unwrap_or_else(|e| panic!("before {shape:?}: the shell's clients are not bound: {e}"));
        let counts = shell_counts(self.ipc);
        match shape {
            Shape::SeveralManagers => self.several_managers(&before),
            Shape::EndAndRelease => self.end_and_release(&before, &counts),
            Shape::DisconnectMidway => self.disconnect_midway(&before),
            Shape::MultiOutputCommit => multi_output_commit(&before, bound),
            Shape::MalformedRequests => self.malformed_requests(),
            Shape::NonFinite => self.non_finite(&before),
            Shape::TotalBudget => self.total_budget(),
            Shape::PartialWrite => self.partial_write(bound),
        }
        bound.expect_told(&format!("after {shape:?}"), &before);
        expect_counts(self.ipc, &format!("after {shape:?}"), &counts);
        assert!(
            matches!(self.ipc.ask(&Request::Version), Response::Ok(_)),
            "after {shape:?}: kokewm answers"
        );
    }

    /// A client of its own with the bar's and the display tool's managers once each.
    fn shell_client(&self) -> (TestClient, Managers) {
        let mut c = self.kokewm.connect();
        c.roundtrip_blocking().expect("a round trip");
        let managers = Managers::bind(&mut c);
        (c, managers)
    }

    fn several_managers(&self, before: &Told) {
        let mut c = self.kokewm.connect();
        c.roundtrip_blocking().expect("a round trip");
        let twice = [Managers::bind(&mut c), Managers::bind(&mut c)];
        until(&mut c, "each manager told as the bound ones", |c| {
            twice.iter().all(|m| m.told_as(c, before))
        });
        drop(c);
    }

    fn end_and_release(&self, before: &Told, counts: &[(&'static str, u64)]) {
        let (mut c, m) = self.shell_client();
        let controls: Vec<_> = c
            .output_names()
            .iter()
            .map(|name| c.output_power(name).expect("a control"))
            .collect();
        until(&mut c, "told as the bound ones", |c| {
            m.told_as(c, before)
                && controls
                    .iter()
                    .all(|&p| c.output_power_events(p) == [OutputPowerEvent::Mode(POWER_ON)])
        });
        for index in 0..c.taskbar_toplevels(m.taskbar).len() {
            c.destroy_taskbar_handle(m.taskbar, index)
                .expect("a handle");
        }
        c.stop_taskbar(m.taskbar);
        c.stop_workspaces(m.workspaces);
        for head in c.told_heads(m.heads) {
            for mode in head.modes {
                c.release_output_mode(mode);
            }
            c.release_output_head(head.head.expect("the head's object"));
        }
        c.stop_output_manager(m.heads);
        for control in controls {
            c.destroy_output_power(control);
        }
        c.destroy_output_power_manager();
        until(&mut c, "every manager finished", |c| {
            c.taskbar_events(m.taskbar)
                .contains(&TaskbarEvent::Finished)
                && c.workspaces_finished(m.workspaces)
                && c.output_management_events()
                    .contains(&OutputManagementEvent::ManagerFinished(m.heads))
        });
        for group in 0..c.workspace_groups(m.workspaces).len() {
            c.destroy_workspace_group(m.workspaces, group);
        }
        for workspace in 0..c.told_workspaces(m.workspaces).len() {
            c.destroy_workspace(m.workspaces, workspace);
        }
        c.roundtrip_blocking().expect("a round trip");
        expect_counts(
            self.ipc,
            "everything released, the client connected",
            counts,
        );
        c.roundtrip_blocking()
            .expect("the client that released everything is still connected");
        drop(c);
    }

    fn disconnect_midway(&self, before: &Told) {
        let (mut c, m) = self.shell_client();
        until(&mut c, "told as the bound ones", |c| m.told_as(c, before));
        let serial = c.output_serial(m.heads).expect("a serial");
        let configuration = c.create_output_configuration(m.heads, serial);
        let head = c.told_heads(m.heads)[0].head.expect("the head's object");
        let enabled = c.enable_output_head(configuration, head);
        c.set_output_head_scale(enabled, 2.0);
        let inactive = c
            .told_workspaces(m.workspaces)
            .iter()
            .position(|w| !w.removed && w.state & WORKSPACE_ACTIVE == 0)
            .expect("an inactive workspace");
        c.activate_workspace(m.workspaces, inactive);
        let name = c.output_names()[0].clone();
        c.output_power(&name).expect("a control");
        c.roundtrip_blocking().expect("a round trip");
        drop(c);
    }

    fn malformed_requests(&self) {
        let (mut c, m) = self.shell_client();
        until(&mut c, "the heads told", |c| {
            c.output_serial(m.heads).is_some()
        });
        let serial = c.output_serial(m.heads).expect("a serial");
        let head = c.told_heads(m.heads)[0].head.expect("the head's object");
        let configuration = c.create_output_configuration(m.heads, serial);
        c.enable_output_head(configuration, head);
        c.enable_output_head(configuration, head);
        assert!(
            c.roundtrip_blocking().is_err(),
            "a head enabled twice ends its client (already_configured_head)"
        );
        for line in [
            &b"not json\n"[..],
            b"{\"request\":\"no_such_request\"}\n",
            b"{\"request\":\"output_scale\"}\n",
            b"[1, 2, 3]\n",
        ] {
            assert_bad_request(&self.ipc.ask_line(line), line);
        }
    }

    fn non_finite(&self, before: &Told) {
        let output = &before.heads[0].name;
        for number in ["1e999", "-1e999", "NaN", "Infinity"] {
            let line = format!(
                "{{\"request\":\"output_scale\",\"output\":\"{output}\",\"scale\":{number}}}\n"
            );
            assert_bad_request(&self.ipc.ask_line(line.as_bytes()), line.as_bytes());
        }
        for scale in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let (mut c, m) = self.shell_client();
            until(&mut c, "the heads told", |c| {
                c.output_serial(m.heads).is_some()
            });
            let serial = c.output_serial(m.heads).expect("a serial");
            let configuration = c.create_output_configuration(m.heads, serial);
            for head in c.told_heads(m.heads) {
                let enabled = c.enable_output_head(configuration, head.head.expect("an object"));
                c.set_output_head_scale(enabled, scale);
            }
            c.apply_output_configuration(configuration);
            let answered = poll(TIMEOUT, POLL, || {
                if c.roundtrip_blocking().is_err() {
                    return Some(None);
                }
                let answers = c.configuration_answers(configuration);
                (!answers.is_empty()).then_some(Some(answers))
            });
            match answered {
                Some(None) => {}
                Some(Some(answers)) => assert!(
                    !answers.contains(&OutputManagementEvent::Succeeded(configuration)),
                    "a scale of {scale} is applied: {answers:?}"
                ),
                None => panic!("a scale of {scale}: neither an answer nor an error"),
            }
        }
    }

    fn total_budget(&self) {
        let cap = SubscriberLimits::default().subscribers;
        let now = usize::try_from(self.ipc.kind("ipc.subscribers").count).expect("small");
        let mut placed: Vec<_> = (now..cap).map(|_| self.ipc.subscribe()).collect();
        for subscriber in &mut placed {
            subscriber.read_until("a subscriber's snapshot", TIMEOUT, |r| {
                matches!(r.first(), Some(Received::Sync { .. }))
            });
        }
        let mut refused = self.ipc.subscribe();
        let answer = poll(TIMEOUT, POLL, || refused.read().err());
        assert!(
            matches!(answer, Some(StreamError::Refused { .. })),
            "the subscriber past the cap of {cap}: {answer:?}"
        );
        drop(refused);
        drop(placed);
    }

    fn partial_write(&self, bound: &mut ShellBound) {
        let mut stalled = self.ipc.subscribe();
        stalled.read_until("the snapshot", TIMEOUT, |r| !r.is_empty());
        let mut app = InputClient::connect(self.kokewm);
        let window = app.map(WINDOW);
        let mut held = 0;
        let mut last = String::new();
        for change in 0..APP_ID_CHANGES {
            last = app_id(change);
            let client = app.client();
            client.set_app_id(window, &last).expect("an app_id");
            client.commit(window).expect("a commit");
            client.roundtrip_blocking().expect("a round trip");
            if change % SETTLE_EVERY == 0 {
                held = held.max(self.ipc.kind("ipc.subscribers").bytes);
                bound
                    .settle()
                    .unwrap_or_else(|e| panic!("while a subscriber stalls: {e}"));
            }
        }
        assert!(
            held > 0,
            "kokewm never held bytes of the stalled subscriber's: nothing was left unwritten"
        );
        stalled.read_until("the last app_id, late", TIMEOUT * 3, |r| {
            told_app_id(r, &last)
        });
        app.client().unmap(window).expect("unmapped");
        app.client().roundtrip_blocking().expect("a round trip");
        drop(app);
        drop(stalled);
    }
}

/// The bar's and the display tool's managers of a shape's client.
struct Managers {
    taskbar: ClientTaskbar,
    workspaces: ClientWorkspaces,
    heads: ClientOutputManager,
}

impl Managers {
    fn bind(c: &mut TestClient) -> Self {
        Self {
            taskbar: c.bind_taskbar(3).expect("the foreign-toplevel manager"),
            workspaces: c.bind_workspaces().expect("the workspace manager"),
            heads: c.bind_output_manager(4).expect("the output manager"),
        }
    }

    /// Whether `c` was told by these managers what the bound clients were told (`before`).
    fn told_as(&self, c: &TestClient, before: &Told) -> bool {
        Told::toplevels(&c.taskbar_toplevels(self.taskbar)) == before.toplevels
            && Told::workspaces(
                c.workspace_groups(self.workspaces),
                c.told_workspaces(self.workspaces),
            ) == before.workspaces
            && Told::heads(&c.told_heads(self.heads)) == before.heads
    }
}

/// One commit activates the second workspace of each output: one `done`; then the first again.
fn multi_output_commit(before: &Told, bound: &mut ShellBound) {
    let outputs = before.outputs();
    assert!(
        outputs.len() >= 2,
        "a commit over two outputs needs two: {outputs:?}"
    );
    let named = |pick: fn(&[(String, bool)]) -> &str| -> Vec<(&str, &str)> {
        outputs
            .iter()
            .map(|&o| (o, pick(&before.workspaces[o])))
            .collect()
    };
    let others = named(|w| {
        w.iter()
            .find(|(_, active)| !active)
            .map(|(name, _)| name.as_str())
            .expect("an inactive workspace")
    });
    let actives = named(|w| {
        w.iter()
            .find(|(_, active)| *active)
            .map(|(name, _)| name.as_str())
            .expect("an active workspace")
    });
    assert_eq!(
        bound.commit(&others),
        1,
        "one done for a commit over {outputs:?}"
    );
    // The commit back gives the focus back to the window that had it (J-4409): the oracle's
    // `Told` has it activated again with no help from the bar.
    assert_eq!(bound.commit(&actives), 1, "one done for the commit back");
}

fn assert_bad_request(response: &Response, line: &[u8]) {
    assert!(
        matches!(
            response,
            Response::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        ),
        "{:?}: {response:?}",
        String::from_utf8_lossy(line)
    );
}

/// The `n`th app_id of the partial write.
fn app_id(n: usize) -> String {
    let head = format!("f1-partial-{n}-");
    format!("{head}{}", "x".repeat(APP_ID_LENGTH - head.len()))
}

/// Whether a subscriber that `received` was told of an app_id `app_id`: by an event, or by a
/// snapshot after a lag.
fn told_app_id(received: &[Received], app_id: &str) -> bool {
    received.iter().any(|r| match r {
        Received::Event {
            event: Event::ToplevelChanged(change),
            ..
        } => change.app_id.as_deref() == Some(app_id),
        Received::Event {
            event: Event::ToplevelAdded(added),
            ..
        } => added.app_id == app_id,
        Received::Sync { snapshot, .. } => snapshot
            .toplevels
            .as_ref()
            .is_some_and(|t| t.iter().any(|t| t.app_id == app_id)),
        _ => false,
    })
}

/// Round trips `c` until `done` holds.
fn until(c: &mut TestClient, what: &str, done: impl Fn(&TestClient) -> bool) {
    let reached = poll(TIMEOUT, POLL, || {
        c.roundtrip_blocking()
            .unwrap_or_else(|e| panic!("{what}: the connection failed: {e:?}"));
        done(c).then_some(())
    });
    assert!(reached.is_some(), "{what} within {TIMEOUT:?}");
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use koke_ipc::Received;
    use koke_ipc::event::{Event, Snapshot, ToplevelChange};

    use super::{APP_ID_LENGTH, Shape, app_id, told_app_id};

    /// The shapes whose policy side has no e2e path name its tests, and they are there.
    #[test]
    fn the_policy_side_of_a_shape_names_tests_that_are_there() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for shape in Shape::ALL {
            for file in shape.also_in() {
                assert!(root.join(file).is_file(), "{shape:?}: no {file}");
            }
        }
        for shape in [
            Shape::MalformedRequests,
            Shape::NonFinite,
            Shape::TotalBudget,
        ] {
            assert!(
                !shape.also_in().is_empty(),
                "{shape:?} names its policy side"
            );
        }
    }

    /// The partial write's app_ids are of one length and each another; the last is told by an
    /// event or by a snapshot after a lag.
    #[test]
    fn the_partial_write_finds_its_last_app_id_in_an_event_or_a_snapshot() {
        assert_eq!(app_id(0).len(), APP_ID_LENGTH);
        assert_eq!(app_id(1999).len(), APP_ID_LENGTH);
        assert_ne!(app_id(1), app_id(11));
        let change = |id: &str| Received::Event {
            seq: 2,
            event: Event::ToplevelChanged(ToplevelChange {
                id: "t1".into(),
                app_id: Some(id.into()),
                output: None,
                state: None,
            }),
        };
        assert!(told_app_id(&[change("a"), change("b")], "b"));
        assert!(!told_app_id(&[change("a")], "b"));
        let sync = Received::Sync {
            seq: 3,
            revision: 9,
            snapshot: Snapshot::default(),
        };
        assert!(!told_app_id(&[sync], "b"));
    }
}
