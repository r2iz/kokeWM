// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays a vector to a policy as kokeWM would, and checks the contract at every step.

use std::collections::BTreeMap;
use std::time::Duration;

use koke_policy::bundle;
use koke_policy::check;
use koke_policy::contract::{
    Answer, BindingAction, CallbackId, Command, Event, Reply, Request, RequestKind, World,
};

use crate::vectors::{Step, Vector};

/// A policy's answer to one request, as kokeWM received it.
pub(crate) struct Answered {
    /// The answer; its `seq` names the request it answers.
    pub(crate) answer: Answer,
    /// From sending the request to receiving the answer.
    pub(crate) took: Duration,
    /// The commands the policy sent on its own while kokeWM awaited the answer.
    pub(crate) commands: Vec<Command>,
}

/// A policy as kokeWM talks to it: in sessions, each starting from the whole world.
pub(crate) trait Subject {
    /// A session of the contract's `version` starts on `world`: the commands the policy
    /// sends before anything else.
    fn connect(&mut self, world: &World, version: u32) -> Vec<Command>;

    /// Asks `request` on `world` (which kokeWM sends again first when it changed).
    fn request(&mut self, world: &World, request: &Request) -> Answered;

    /// Tells the policy of `event`, which `world` shows: the commands it sends on it.
    fn notify(&mut self, world: &World, event: &Event) -> Vec<Command>;

    /// kokeWM ends the session.
    fn disconnect(&mut self);
}

/// The time kokeWM gives each kind of request (kokewm-core's `app::policy::budget`).
fn budget(kind: &RequestKind) -> Duration {
    match kind {
        RequestKind::Manage { .. } | RequestKind::Activate { .. } => Duration::from_millis(100),
        RequestKind::Binding { .. } => Duration::from_millis(50),
        RequestKind::ActivateGroup { .. } | RequestKind::Toplevel(_) => Duration::from_millis(100),
    }
}

/// Plays `vector` to `subject` in the vector's stage; panics, naming the step, where the
/// subject breaks the contract: a batch of commands (an answer's along included) that
/// kokeWM's check of the stage refuses any of (one that names a window not in the world
/// among them), a placement it refuses, an answer of another kind or `seq` than its request's
/// or after its budget, a placement other than the vector expects. Returns the steps it
/// skipped: the presses `ifBound` of keys the subject bound to no callback.
pub(crate) fn run(vector: &Vector, subject: &mut dyn Subject) -> Vec<String> {
    let mut play = Play {
        subject,
        version: vector.stage,
        world: None,
        callbacks: None,
        seq: 0,
        skipped: Vec::new(),
    };
    for (n, step) in vector.steps.iter().enumerate() {
        play.step(step, &format!("{} step {n}", vector.name));
    }
    play.end_session();
    play.skipped
}

struct Play<'s> {
    subject: &'s mut dyn Subject,
    /// The contract's version of the sessions.
    version: u32,
    world: Option<World>,
    /// While a session is open: the callback of each keys the policy bound to one.
    callbacks: Option<BTreeMap<String, CallbackId>>,
    /// The last request's `seq` (kokeWM never numbers two requests alike).
    seq: u64,
    /// The steps skipped, as `at` names them.
    skipped: Vec<String>,
}

impl Play<'_> {
    fn step(&mut self, step: &Step, at: &str) {
        match step {
            Step::World(world) => self.world = Some(world.clone()),
            Step::Reconnect => self.end_session(),
            Step::Manage {
                id,
                hints,
                pointer,
                expect,
            } => {
                let kind = RequestKind::Manage {
                    id: *id,
                    hints: hints.clone(),
                    pointer: *pointer,
                };
                let Reply::Manage(placed) = self.ask(kind, at) else {
                    panic!("{at}: a manage request is answered with a placement");
                };
                let world = self.world(at);
                let parent = world.windows.iter().find(|w| Some(w.id) == hints.parent);
                let beside = parent.and_then(|parent| parent.output);
                if let Err(e) = check::manage(placed.clone(), beside, world) {
                    panic!("{at}: kokeWM refuses the placement {placed:?}: {e}");
                }
                if let Some(expect) = expect {
                    assert_eq!(
                        &placed, expect,
                        "{at}: the placement kokeWM's two policies give"
                    );
                }
            }
            Step::Press {
                keys,
                pointer,
                if_bound,
            } => {
                self.open(at);
                let bound = self
                    .callbacks
                    .as_ref()
                    .and_then(|callbacks| callbacks.get(keys))
                    .copied();
                let callback = match bound {
                    Some(callback) => callback,
                    None if *if_bound => {
                        self.skipped.push(format!("{at} ({keys})"));
                        return;
                    }
                    None => panic!("{at}: the policy bound {keys} to no callback"),
                };
                let Reply::Commands(commands) = self.ask(
                    RequestKind::Binding {
                        callback,
                        pointer: *pointer,
                    },
                    at,
                ) else {
                    panic!("{at}: a binding is answered with commands");
                };
                self.accept(&commands, at);
            }
            Step::Activate { id, token, source } => {
                let kind = RequestKind::Activate {
                    id: *id,
                    token: Some(token.clone()),
                    source: *source,
                    mode: None,
                };
                let reply = self.ask(kind, at);
                assert!(
                    matches!(reply, Reply::Allow(_)),
                    "{at}: an activation is answered with a yes or no, not {reply:?}"
                );
            }
            Step::ActivateGroup {
                output,
                group,
                cause,
            } => {
                let kind = RequestKind::ActivateGroup {
                    output: *output,
                    group: *group,
                    cause: *cause,
                    mode: None,
                };
                let reply = self.ask(kind, at);
                assert!(
                    matches!(reply, Reply::ActivateGroup(_)),
                    "{at}: a group switch is answered with a yes or no, not {reply:?}"
                );
            }
            Step::Event(event) => {
                self.open(at);
                let world = self.world.as_ref().expect("a session has a world");
                let commands = self.subject.notify(world, event);
                self.accept(&commands, at);
            }
        }
    }

    fn world(&self, at: &str) -> &World {
        self.world
            .as_ref()
            .unwrap_or_else(|| panic!("{at}: the vector shows no world before it"))
    }

    /// Starts a session unless one is open.
    fn open(&mut self, at: &str) {
        if self.callbacks.is_some() {
            return;
        }
        let world = self.world(at).clone();
        let opening = self.subject.connect(&world, self.version);
        self.callbacks = Some(BTreeMap::new());
        self.accept(&opening, &format!("{at} (the session's opening)"));
    }

    fn end_session(&mut self) {
        if self.callbacks.take().is_some() {
            self.subject.disconnect();
        }
    }

    /// Asks `kind` on the world: the reply, after the checks every answer passes.
    fn ask(&mut self, kind: RequestKind, at: &str) -> Reply {
        self.open(at);
        self.seq += 1;
        let budget = budget(&kind);
        let request = Request {
            seq: self.seq,
            budget_ms: u32::try_from(budget.as_millis()).expect("a budget of milliseconds"),
            kind,
        };
        let world = self.world.as_ref().expect("a session has a world");
        let answered = self.subject.request(world, &request);
        self.accept(&answered.commands, at);
        self.accept(
            &answered.answer.along,
            &format!("{at} (the answer's along)"),
        );
        assert_eq!(
            answered.answer.seq, request.seq,
            "{at}: an answer carries its request's seq"
        );
        assert!(
            answered.took <= budget,
            "{at}: answered after {:?}, over the budget of {budget:?}",
            answered.took
        );
        answered.answer.reply
    }

    /// Checks `commands` as kokeWM checks a batch before it applies it (each command on the
    /// world the batch's earlier ones leave, in the session's version), and follows the
    /// bindings they declare.
    fn accept(&mut self, commands: &[Command], at: &str) {
        let world = self.world(at);
        let checked = bundle::check(commands.to_vec(), world, self.version);
        if let Some((n, e)) = checked.refused.first() {
            panic!("{at}: kokeWM refuses {:?}: {e}", commands[*n]);
        }
        let declared = commands.iter().rev().find_map(|command| match command {
            Command::SetBindings(decls) => Some(decls),
            _ => None,
        });
        if let (Some(decls), Some(callbacks)) = (declared, self.callbacks.as_mut()) {
            *callbacks = decls
                .iter()
                .filter_map(|decl| match decl.action {
                    BindingAction::Callback(id) => Some((decl.spec.trim().to_owned(), id)),
                    BindingAction::Focused(_) => None,
                })
                .collect();
        }
    }
}
