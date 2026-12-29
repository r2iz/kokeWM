// SPDX-License-Identifier: GPL-3.0-or-later
//! The window-management policy as the app reaches it (m2-plan 3.9–3.12, 4.3): a
//! [`PolicyPort`] carries requests, events and decisions to and from one policy, and
//! [`Failover`] is the one place that answers in its stead when it is late or away.
//!
//! The policy is the policy process (the C# host, [`remote`]) once one is connected and
//! has said `Hello`; the built-in FloatingPolicy answers in its stead, and is the policy
//! while none is. The app asks the policy where each new window goes (its initial
//! configure waits for the answer, or for the deadline), tells it what happens to the
//! windows and outputs, and applies what it decides: every command and reply is checked
//! against the world it was decided from (`koke_policy::check`) and converted by the
//! [`bridge`] alone.
//!
//! The policy's key bindings ([`bindings`]; FloatingPolicy's from the start) are carried
//! out here when the key router hands them over: a binding of a window action acts on the
//! focused window at once, as a command of the policy would; a callback binding is a
//! request to the policy that declared it, whose answer the input waits for (in the hold
//! queue, `app::input`), up to its deadline. While the policy process does not decide, its
//! callback bindings do what FloatingPolicy binds the same keys to, or nothing.
//!
//! The policy's commands come in batches (one `Commands`, or an answer with the commands
//! decided along with it), each checked as one against the world as the commands before it
//! leave it, and applied as one (`koke_policy::bundle`, ADR-022 decisions 15, 17): its
//! declarations (key bindings, animation rules, snap zones, groups: [`declarations`]), its
//! commands, then the groups kokeWM moves for the groups to be declared ones. What the
//! session's version of the contract does not have is refused (warned once for each kind),
//! and the parts of declarations kokeWM refused are told (`DeclarationsRefused`).
//!
//! From version 3 (M6), the policy declares the UI too (its slots and the windows' diffs,
//! checked as one after the batch: `koke_policy::ui`), and the images it names
//! (`DeclareImage`, kept in [`images`]); kokeWM tells it what the user did on its UI
//! (`Event::Ui`), what a window's rebuild needs (`Event::UiState`) and the images it evicted
//! (`ImagesEvicted`, once a loop: [`State::trim_policy_images`]), and asks it what a taskbar
//! asks of a window ([`toplevel`]). A session of version 2 is sent none of it, and its
//! welcome puts kokeWM's own UI back (m6-stage3-freeze 2).
//!
//! From version 2, the commands a host decides along with an answer apply with it, or not
//! at all: an answer kokeWM drops (late, of another kind, for a window that went, an
//! activation its own rules held off) drops them too, and the host is told
//! (`AnswerDropped`). kokeWM asks the policy before it switches an output's group itself
//! (`RequestKind::ActivateGroup`, [`State::ask_group_switch`]), and before a taskbar's commit
//! does (`app::workspaces`, which bundles the answers).
//!
//! The loop reaches the policy through [`State::connect_policy`] (the policy host's
//! connection, from its supervisor), [`State::policy_readable`] and
//! [`State::policy_writable`] (the connection's readiness), [`State::close_policy`] (the
//! host's process exited), [`State::policy_given_up`] (its supervisor gave up on it), and
//! [`State::policy_due`] at [`State::policy_deadline`].
//!
//! [`Failover`]: failover::Failover

pub(crate) mod bindings;
pub(crate) mod bridge;
pub(crate) mod declarations;
pub(crate) mod failover;
pub(crate) mod images;
pub(crate) mod messages;
pub(crate) mod remote;
mod shaders;
#[cfg(all(test, feature = "testkit"))]
mod tests;
pub(crate) mod toplevel;
pub(crate) mod window_requests;

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use koke_policy::check::{self, Rejected};
use koke_policy::contract::ui::{UiDecoration, UiEventKind, UiNodeId};
use koke_policy::contract::{
    ActivateGroupReply, BindingAction, BindingDecl, Command, DeclareImage, DeclareShader, Event,
    GroupDecl, GroupId, GroupSwitchCause, PolicyOutputId, PolicyWindowId, Reply, RequestKind,
    UiEvent, UiSlotId, UiStateNotice, World,
};
use koke_policy::declarations::Setting;
use koke_policy::effect::EffectChange;

use koke_policy::session::PROTOCOL_VERSION;
use koke_policy::ui::UiChange;
use koke_policy::{FloatingPolicy, bundle, groups, transition};
use koke_resource::census::Census;
use koke_time::{Clock, MonoTime};

use super::State;
use super::activation::{Asker, TokenClaim};
use super::clock::MonotonicClock;
use super::effects::declared::FxCompiles;
use super::effects::simulations::FxSimulates;
use super::overview::modes::contract::SceneChecks;
use super::overview::{Asked, Picked};
use super::session_restore::RestoredGroup;
use super::transitions::TransitionChoice;
use crate::input::OutputId;
use crate::input::binding::{BindingSpec, ModKey, PolicyBindingId, Tier};
use crate::input::table::{BindingRefused, BindingTable, DeclareError};
use crate::wm::WindowId;
use bindings::{Declarer, PolicyBindings, Refused};
use bridge::{Change, Effect, NewWindow};
use declarations::effects::WithShaders;
use declarations::{Declarations, Held};
use failover::{Addressee, Failover};
use images::{ImageBudget, ImageStore};
use remote::{ConnectionId, Heard, Remote, RemoteError, RemoteLimits};
use toplevel::TaskbarRequests;

/// The GPU copy of a policy image that the image store keeps with it: the renderer's texture
/// handle the decorations' drawing uploads (`app::ui::paint::images`; m6-plan U4).
pub(crate) type ImageTexture =
    crate::app::ui::paint::images::ImageCopy<crate::vk_smithay::texture::VkTexture>;

/// The buttons a UI event names (`BTN_LEFT`, `BTN_RIGHT`, `BTN_MIDDLE`; m6-stage3-freeze 1.5):
/// another button's click is not told.
const UI_BUTTONS: [u32; 3] = [0x110, 0x111, 0x112];

/// The key of `warned` that says the policy declared effects of version 4.
const EFFECTS_FIRST_DECLARED: &str = "DeclareEffect (first declared)";
/// The WARN of a host before the fourth stage welcomed on the emergency path (AU-3: 12 の 15
/// (a), J-6293), once a session.
const STAGE_3_AT_ONCE: &str = "a host before the fourth stage, at once";

/// How many rounds of decisions one poll applies: the decisions of a round may make events
/// whose commands come in the next.
const MAX_ROUNDS: usize = 16;

/// The lines of each kind a host's messages write of one window (its answers to rebuild
/// notices, its patches dropped) in a [`HOST_LINES_PERIOD`]; the windows not in the world
/// share one such budget. The rest are counted and told later in one line
/// (`app::line_budget`; J-5088 (1)): a broken or hostile host cannot flood kokewm.log, and a
/// host that answers a user's title changes stays far within it.
pub(crate) const HOST_LINES: u32 = 16;
/// The period of [`HOST_LINES`].
pub(crate) const HOST_LINES_PERIOD: std::time::Duration = std::time::Duration::from_secs(10);

/// The most events the tests record: a test past it has run away.
#[cfg(test)]
const MAX_TOLD: usize = 100_000;

/// How long a policy has to answer a request of `kind` (m2-plan 14.3): a new window's
/// placement, an activation, a group's switch and a taskbar's request 100 ms, a binding 50 ms
/// (the input waits for it).
pub(crate) fn budget(kind: &RequestKind) -> Duration {
    match kind {
        RequestKind::Manage { .. }
        | RequestKind::Activate { .. }
        | RequestKind::ActivateGroup { .. }
        | RequestKind::Toplevel(_) => Duration::from_millis(100),
        RequestKind::Binding { .. } => Duration::from_millis(50),
    }
}

/// Identifies one request.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RequestId(pub(crate) u64);

/// Who answered a request in the policy host: its own number of the request, and the
/// version of the contract its session speaks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Answered {
    pub(crate) seq: u64,
    pub(crate) version: u32,
}

/// What a policy decided.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Decision {
    /// The answer to request `id`, with the commands decided along with it (version 2);
    /// `host` is the policy host's, `None` when FloatingPolicy answered.
    Reply {
        id: RequestId,
        reply: Reply,
        along: Vec<Command>,
        host: Option<Answered>,
    },
    /// Commands the policy sent on its own (after an event, say), in a session of
    /// `version` (FloatingPolicy's in the latest).
    Commands {
        commands: Vec<Command>,
        version: u32,
    },
    /// Commands the policy host sent while the user had handed the policy over to
    /// FloatingPolicy: only their declarations are kept, for when it is handed back.
    Held {
        commands: Vec<Command>,
        version: u32,
    },
    /// kokeWM dropped the policy host's answer to its request `seq` (it came late, say): the
    /// host is told.
    Dropped { seq: u64 },
    /// A policy host said `Hello` and was welcomed in `version`.
    Welcomed { version: u32 },
    /// The policy host asked for the whole world and was sent it, after changes it may have lost:
    /// what it answered until now may be of the world before them.
    Resynced,
    /// The policy host declared an image (version 3).
    Image(DeclareImage),
    /// The policy host declared a shader (version 4).
    Shader(DeclareShader),
}

/// The commands a policy decided along with an answer, as kokeWM applies them with it or
/// drops them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Along {
    pub(crate) commands: Vec<Command>,
    /// The version of the contract they were decided in.
    pub(crate) version: u32,
    /// The policy host's number of the request answered (`None`: FloatingPolicy's answer),
    /// which it is told of when kokeWM drops the answer.
    pub(crate) seq: Option<u64>,
}

/// A switch of an output's group kokeWM asked the policy about.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Switch {
    pub(super) output: OutputId,
    pub(super) group: GroupId,
}

/// Who asked for a switch of an output's group: the overview mode that waits for the answer
/// to its choice learns of it ([`State::overview_answered`]), not of a taskbar's (J-3999: each
/// applies as it is answered).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum SwitchOrigin {
    /// An overview mode's choice (`State::ask_group_switch_in`: every switch kokeWM asks one at a
    /// time per output).
    Overview,
    /// A taskbar's commit (`app::workspaces`).
    Taskbar,
}

/// Carries the contract to one policy and its decisions back. A port only carries: what
/// happens when the policy is late or away is [`Failover`](failover::Failover)'s.
pub(crate) trait PolicyPort {
    /// Sends a request of `kind`, made with `world` at `now`; its answer comes from
    /// [`poll`](Self::poll).
    fn request(&mut self, kind: RequestKind, world: &World, now: MonoTime) -> RequestId;

    /// Tells the policy of `ev`, which `world` already shows. Returns whether it is on its way
    /// to the policy, which has not handled it yet: not if no policy answers, if its version of
    /// the contract has no such event, or if its connection broke.
    fn notify(&mut self, ev: Event, world: &World) -> bool;

    /// Adds what the policy decided by `now` (when the port received it) and was not
    /// added before to `out`, in the order it decided. `now` never goes back.
    fn poll(&mut self, now: MonoTime, out: &mut Vec<Decision>);

    /// When [`poll`](Self::poll) has something to do next, if the port knows.
    fn next_deadline(&self) -> Option<MonoTime>;

    /// Whether the policy answers requests now (a policy process that is connected and
    /// has said `Hello`).
    fn answering(&self) -> bool;

    /// Whether the policy is asked requests of `kind` (the version of the contract it speaks
    /// has them).
    fn takes(&self, _kind: &RequestKind) -> bool {
        true
    }
}

/// Who decides for the policy (`State::policy_host`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostDecides {
    /// The policy host answers.
    Up,
    /// No host answers (none connected yet, or one restarting): kokeWM's own policy decides.
    Failover,
    /// kokeWM gave up restarting the host: its own policy decides.
    GivenUp,
    /// The user handed the policy over to kokeWM's own (the emergency combination).
    Evacuated,
}

/// The policy host as `State::policy_host` tells it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PolicyHost {
    pub(crate) decides: HostDecides,
    /// The stage of the contract the connected host speaks, once it said `Hello`.
    pub(crate) stage: Option<u32>,
}

/// The policy as the app holds it: the port, the new windows it was asked to place, the
/// bindings whose answers are awaited, its declarations, the serial of the worlds it was
/// shown, and the clock its requests are timed by.
pub(crate) struct PolicyLink {
    port: Failover<Remote, FloatingPolicy>,
    /// The windows whose placement the policy was asked for, by request.
    managing: BTreeMap<RequestId, WindowId>,
    /// The callback bindings the policy was asked about and has not answered.
    awaited: BTreeSet<RequestId>,
    /// The windows the policy was asked to activate (`app::activation`), and who asked, by
    /// request.
    activating: BTreeMap<RequestId, (WindowId, Asker)>,
    /// Those of `activating` the user picked in a switcher or an overview: the input waits
    /// for their answers (judgment-log 142).
    picked: BTreeSet<RequestId>,
    /// The switches of groups the policy was asked about, by request.
    switching: BTreeMap<RequestId, Switch>,
    /// Those of `switching` a mode of windows asked for (its send's `follow`): the input waits
    /// for their answers, as for a picked activation's (M8 R2 F1-2).
    picked_switches: BTreeSet<RequestId>,
    /// What taskbars asked of the windows (`toplevel`).
    taskbar: TaskbarRequests,
    declarations: Declarations,
    /// The images the policy declared.
    images: ImageStore<ImageTexture>,
    /// The shaders the policy declared on its connection, and the session's checks of them.
    pub(super) shaders: crate::app::shaders::declared::DeclaredShaders,
    /// The pipelines of the ready shaders the declared effects draw with (wave G's JOIN).
    pipelines: crate::app::shaders::pipelines::ShaderPipelines,
    /// Last steady-state input key for [`State::follow_shader_pipelines`].
    last_pipelines_key: Option<(u64, usize, u64, u64, u64, u64)>,
    /// The shader each declared effect names, and the one it named before (J-7229).
    named: shaders::NamedShaders,
    /// The (effect id, shader key) of the effects under way, as the last loop found them: each
    /// draws with the shader it started with until it ends (CXR2-2).
    running: BTreeSet<(u32, crate::app::shaders::source::ShaderKey)>,
    /// The user pipelines the renderer's frames find built now (G5: what a user's shader is
    /// admitted to its trial by).
    built: std::collections::HashSet<koke_render::UserDrawKey>,
    /// The user pipelines built once on this machine: those of this session's generations, and
    /// those of the copy's shaders read at the start (their copy was written once theirs were
    /// built). m7-plan 4.8: the copy holds a shader only once its pipeline was.
    ever_built: std::collections::HashSet<koke_render::UserDrawKey>,
    /// The pins of the images the policy's UI names while no window may show it: kept while
    /// the policy is handed over, or handed back ([`State::follow_held_policy_ui`]).
    held_ui_pins: Vec<images::ImagePins>,
    /// The windows the UI handed back waits for: its pins go at a loop's end once each shows
    /// what it takes of it, or went, at the next one if none waits
    /// ([`PolicyLink::follow_handed_back_ui`]; `None`: the UI is not one handed back).
    handed_back_to: Option<BTreeSet<WindowId>>,
    /// The latest number of the notices of each window's rebuild of each slot.
    rebuilds: BTreeMap<(UiSlotId, PolicyWindowId), u32>,
    /// What is warned or said once a session: the kinds of commands refused for their version,
    /// the first declared effects, a host before the fourth stage on the emergency path.
    warned: BTreeSet<&'static str>,
    /// When the user's messages went to the policy.
    messages: messages::Messages,
    /// kokeWM gave up restarting the policy host, and no host was welcomed since.
    given_up: bool,
    /// How many policy hosts were welcomed, and how many batches reset the declarations,
    /// since kokeWM started: counted in the log alone (ADR-022 decision 15; J-1293).
    connections: u64,
    resets: u64,
    /// The serial of the latest world.
    serial: u64,
    /// The host's connection as the latest poll saw it open (`State::note_policy_connection`).
    connection: Option<ConnectionId>,
    /// kokeWM's copy of the policy's declarations of the fourth stage (`None`: the session
    /// keeps none; `app::declared_copy`).
    pub(super) declared_copy: Option<crate::app::declared_copy::DeclaredCopy>,
    /// Whether kokeWM's built-in effects stand in for the default package's (E4's PARITY
    /// retires them: `app::declared_copy::source`).
    pub(super) built_ins: crate::app::declared_copy::source::BuiltIns,
    clock: Box<dyn Clock>,
    /// Every event the policy was told, in order.
    #[cfg(test)]
    told: Vec<Event>,
}

impl PolicyLink {
    /// No policy process yet: the built-in FloatingPolicy, with its bindings; the images
    /// counted in `census`.
    pub(crate) fn new(census: &Census) -> Self {
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        // The input gets the table once the state sets the base (`State::new`).
        let _table = bindings.declare(FloatingPolicy::bindings(), Declarer::Builtin);
        Self {
            port: Failover::new(Remote::new(RemoteLimits::default()), FloatingPolicy::new()),
            managing: BTreeMap::new(),
            awaited: BTreeSet::new(),
            activating: BTreeMap::new(),
            picked: BTreeSet::new(),
            switching: BTreeMap::new(),
            picked_switches: BTreeSet::new(),
            taskbar: TaskbarRequests::default(),
            declarations: Declarations::new(bindings),
            images: ImageStore::new(census, ImageBudget::PLAN),
            #[cfg(not(test))]
            shaders: crate::app::shaders::declared::DeclaredShaders::of_this_build(),
            #[cfg(test)]
            shaders: crate::app::shaders::declared::DeclaredShaders::unanswered(),
            #[cfg(not(test))]
            pipelines: crate::app::shaders::pipelines::ShaderPipelines::of_this_build(),
            #[cfg(test)]
            pipelines: crate::app::shaders::pipelines::ShaderPipelines::never(),
            last_pipelines_key: None,
            named: shaders::NamedShaders::default(),
            running: BTreeSet::new(),
            built: std::collections::HashSet::new(),
            ever_built: std::collections::HashSet::new(),
            held_ui_pins: Vec::new(),
            handed_back_to: None,
            rebuilds: BTreeMap::new(),
            warned: BTreeSet::new(),
            messages: messages::Messages::default(),
            given_up: false,
            connections: 0,
            resets: 0,
            serial: 0,
            connection: None,
            declared_copy: None,
            built_ins: crate::app::declared_copy::source::BuiltIns::default(),
            clock: Box::new(MonotonicClock),
            #[cfg(test)]
            told: Vec::new(),
        }
    }

    /// Whether the answer to a binding is awaited: the input waits for it.
    pub(super) fn awaits_binding(&self) -> bool {
        !self.awaited.is_empty()
    }

    /// Whether the answer to the activation of a window the user picked (a switcher's, an
    /// overview's) is awaited: the input waits for it too.
    pub(super) fn awaits_picked_activation(&self) -> bool {
        !self.picked.is_empty()
    }

    /// Whether the answer to a switch of a group a mode of windows asked for (its send's
    /// `follow`) is awaited: the input waits for it too.
    pub(super) fn awaits_picked_switch(&self) -> bool {
        !self.picked_switches.is_empty()
    }

    /// Whether the policy's placement of new window `id` is awaited: its initial configure
    /// waits for it.
    pub(super) fn awaits_placement(&self, id: WindowId) -> bool {
        self.managing.values().any(|&window| window == id)
    }

    /// Makes the input wait as for the answer to a binding that no policy was asked about,
    /// until [`Self::pretend_answered`].
    #[cfg(test)]
    pub(super) fn pretend_awaiting(&mut self) -> RequestId {
        let id = RequestId(u64::MAX);
        self.awaited.insert(id);
        id
    }

    /// The answer [`Self::pretend_awaiting`] waits for came.
    #[cfg(test)]
    pub(super) fn pretend_answered(&mut self, id: RequestId) {
        self.awaited.remove(&id);
    }

    /// Times the policy's requests by `clock` from now on.
    #[cfg(test)]
    pub(super) fn use_clock(&mut self, clock: impl Clock + 'static) {
        self.clock = Box::new(clock);
    }

    /// Connects policy hosts with `limits` from now on (before any is connected).
    #[cfg(test)]
    pub(super) fn use_remote_limits(&mut self, limits: RemoteLimits) {
        self.port = Failover::new(Remote::new(limits), FloatingPolicy::new());
    }

    /// Window `id` unmapped: the answers about its activations the user picked are dropped
    /// (the input waits no more for them). Whether there was one.
    pub(super) fn forget_picked(&mut self, id: WindowId) -> bool {
        let activating = &self.activating;
        let gone: Vec<RequestId> = (self.picked.iter())
            .filter(|request| {
                activating
                    .get(request)
                    .is_some_and(|&(window, _)| window == id)
            })
            .copied()
            .collect();
        for request in &gone {
            self.activating.remove(request);
            self.picked.remove(request);
        }
        !gone.is_empty()
    }

    /// The answers about window `id`'s activations that clients asked for are dropped.
    pub(super) fn forget_client_activations(&mut self, id: WindowId) {
        self.activating
            .retain(|_, (window, asker)| *window != id || !matches!(asker, Asker::Client(_)));
    }

    /// Window `id` went: an answer about its placement or its activation is dropped.
    fn forget(&mut self, id: WindowId) {
        self.managing.retain(|_, window| *window != id);
        self.activating.retain(|_, (window, _)| *window != id);
        let activating = &self.activating;
        self.picked
            .retain(|request| activating.contains_key(request));
        let window = bridge::policy_window(id);
        self.declarations.window_went(window);
        self.rebuilds.retain(|(_, w), _| *w != window);
    }

    /// The images the policy declared (the cursors' pictures read them: `app::cursor`).
    pub(super) fn images(&self) -> &ImageStore<ImageTexture> {
        &self.images
    }

    /// The images the policy declared, as the decorations draw them (`app::ui::paint`).
    pub(crate) fn images_mut(&mut self) -> &mut ImageStore<ImageTexture> {
        &mut self.images
    }

    /// The images, and the shaders the policy declared (an output frame paints the
    /// decorations with both: G6).
    pub(crate) fn images_and_shaders(
        &mut self,
    ) -> (
        &mut ImageStore<ImageTexture>,
        &crate::app::shaders::declared::DeclaredShaders,
    ) {
        (&mut self.images, &self.shaders)
    }

    /// The policy's declarations.
    pub(super) fn declarations(&self) -> &Declarations {
        &self.declarations
    }

    /// The policy's declarations, to change.
    pub(super) fn declarations_mut(&mut self) -> &mut Declarations {
        &mut self.declarations
    }

    /// Once a loop, after the decorations ran (their pins taken): the UI handed back lets go
    /// of its pins once each window it waits for `rests` (shows what it takes of the
    /// declarations, or went; CP-M6-R R5-1).
    pub(crate) fn follow_handed_back_ui(&mut self, rests: impl Fn(WindowId) -> bool) {
        let Some(waiting) = &mut self.handed_back_to else {
            return;
        };
        waiting.retain(|id| !rests(*id));
        if waiting.is_empty() {
            self.handed_back_to = None;
            self.held_ui_pins.clear();
        }
    }

    pub(super) fn now(&self) -> MonoTime {
        self.clock.now()
    }

    #[cfg(test)]
    fn record(&mut self, event: &Event) {
        assert!(
            self.told.len() < MAX_TOLD,
            "a test told the policy too much"
        );
        self.told.push(event.clone());
    }
}

impl State {
    /// Every event the policy was told, in order.
    #[cfg(test)]
    pub(crate) fn policy_events(&self) -> &[Event] {
        &self.policy.told
    }

    /// Window `id` went: what the policy was asked about it is dropped (the commands along a
    /// taskbar's activation that waited for the unlock too, and the host is told), and its
    /// diffs from the UI's slots go.
    pub(super) fn policy_window_went(&mut self, id: WindowId) {
        self.policy.forget(id);
        self.overview_window_went(id);
        if !self.policy.held_ui_pins.is_empty() {
            // Its diffs went from the UI no window may show: so do their pins.
            self.follow_held_policy_ui();
        }
        if let Some(toplevel::Waiting::Allowed { along, .. }) = self.policy.taskbar.forget(id) {
            self.answer_dropped(along.seq);
        }
    }

    /// Window `id` unmapped (its record and its diffs stay): the lines of its patches
    /// dropped held back are told, and its next mapping starts on a fresh budget (J-5159).
    pub(crate) fn policy_window_unmapped(&mut self, id: WindowId) {
        self.policy
            .declarations
            .window_lines_ended(bridge::policy_window(id));
    }

    /// The world as the policy is shown it now.
    #[cfg(test)]
    pub(crate) fn policy_world_now(&mut self) -> World {
        self.policy_world()
    }

    /// The policy declared `rules` as its animation rules (as `SetAnimationRules` does).
    #[cfg(test)]
    pub(crate) fn declare_animation_rules(
        &mut self,
        rules: Vec<koke_policy::contract::AnimationRule>,
    ) {
        self.policy
            .declarations
            .take(Setting::Declared(rules), Setting::Kept);
    }

    /// Who decides for the policy now, and the stage of the contract the connected host
    /// speaks (`kokectl events`' `policy`; m6-plan 4.7).
    pub(crate) fn policy_host(&self) -> PolicyHost {
        let port = &self.policy.port;
        let stage = port.primary().version();
        let decides = if port.handed_over() {
            HostDecides::Evacuated
        } else if port.primary_decides() {
            HostDecides::Up
        } else if self.policy.given_up {
            HostDecides::GivenUp
        } else {
            HostDecides::Failover
        };
        PolicyHost { decides, stage }
    }

    /// Whether a policy host answers (it is connected and said `Hello`).
    #[cfg(test)]
    pub(crate) fn policy_answering(&self) -> bool {
        self.policy.port.primary().answering()
    }

    /// The policy host connected over `stream` (its process just started): it is the policy
    /// once it says `Hello`. Returns the connection's id.
    pub(crate) fn connect_policy(
        &mut self,
        stream: UnixStream,
    ) -> Result<ConnectionId, RemoteError> {
        let now = self.policy.now();
        self.policy.port.primary_mut().connect(stream, now)
    }

    /// The policy's connection `id` can be read: applies what the policy decided, and lets
    /// the input it held go on. Returns whether the connection is still open.
    pub(crate) fn policy_readable(&mut self, id: ConnectionId) -> bool {
        let heard = self.policy.port.primary_mut().hear(id);
        // Most of what a host says (its answers and commands) is sent no world.
        let world = heard
            .as_ref()
            .is_some_and(Heard::wants_the_world)
            .then(|| self.policy_world());
        let now = self.policy.now();
        let remote = self.policy.port.primary_mut();
        let open = heard.is_some_and(|heard| remote.take_heard(id, heard, world.as_ref(), now));
        self.follow_policy();
        open
    }

    /// The policy's connection `id` can be written: sends what waits for the policy.
    /// Returns whether the connection is still open.
    pub(crate) fn policy_writable(&mut self, id: ConnectionId) -> bool {
        let open = self.policy.port.primary_mut().writable(id);
        self.follow_policy();
        open
    }

    /// The policy host's process exited: its connection `id` closes, and FloatingPolicy is
    /// the policy until another one says `Hello`.
    pub(crate) fn close_policy(&mut self, id: ConnectionId) {
        self.policy.port.primary_mut().close(id);
        self.follow_policy();
    }

    /// When the loop wakes for the policy next ([`Self::policy_due`]): a deadline of a
    /// request, a ping, the end of the handshake.
    pub(crate) fn policy_deadline(&self) -> Option<MonoTime> {
        // The decorations' configures, hand-overs and notices and the overlays wait on the
        // policy's timer too (their work runs at the end of the loop it wakes: `app::ui::drive`).
        [
            self.policy.port.next_deadline(),
            self.decorations_deadline(),
            self.declared_copy_deadline(),
            self.overlays_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The loop woke for the policy: applies what is due by now (the answers made in its
    /// stead at the deadlines that passed, say), and lets the input it held go on.
    pub(crate) fn policy_due(&mut self) {
        self.follow_policy();
    }

    /// Whether the input waits for an answer of the policy (`app::input`'s hold): a binding's,
    /// that of the activation of a window the user picked, or that of a switch of a group a
    /// mode of windows asked for.
    pub(super) fn input_waits(&self) -> bool {
        self.policy.awaits_binding()
            || self.policy.awaits_picked_activation()
            || self.policy.awaits_picked_switch()
    }

    /// Applies what the policy decided by now, then lets the input held for its answers go on
    /// if none is awaited any more.
    fn follow_policy(&mut self) {
        self.poll_policy();
        self.follow_declared_copy();
        self.follow_declared_effects();
        self.follow_declared_simulations();
        self.follow_declared_overviews();
        super::input::release_held(self);
    }

    /// The world as the policy sees it now.
    fn policy_world(&mut self) -> World {
        self.policy.serial += 1;
        let keyboard = self.keyboard_owner();
        // Without a monitor there is no desktop to arrange, though virtual outputs go on.
        let desktop = self.outputs.monitors().next().is_some();
        let outputs = self.outputs.iter().filter(|_| desktop);
        bridge::world(
            self.policy.serial,
            &self.windows.world(),
            outputs,
            keyboard.as_ref(),
            self.pointer_location(),
        )
    }

    /// Where the pointer is, as the requests and events that need it carry it.
    fn policy_pointer(&self) -> koke_policy::contract::Point {
        let at = self.pointer_location();
        koke_policy::contract::Point {
            x: at.x(),
            y: at.y(),
        }
    }

    /// Takes the policy's key bindings instead of the earlier ones (its `SetBindings`). A
    /// declaration the key router's table refuses is dropped with a WARN, and the policy is
    /// told which it refused (none, too).
    pub(super) fn set_policy_bindings(&mut self, declared: Vec<BindingDecl>) {
        let count = declared.len();
        let (table, refused) = self
            .policy
            .declarations
            .bindings
            .declare(declared, Declarer::Policy);
        tracing::info!(
            count,
            refused = refused.len(),
            "the policy declared its key bindings"
        );
        self.install_policy_bindings(table, refused);
    }

    /// Takes FloatingPolicy's key bindings instead of the earlier ones: kokeWM's own
    /// (`ResetDeclarations`, GiveUp, a handover).
    fn set_builtin_bindings(&mut self) {
        let (table, refused) = self
            .policy
            .declarations
            .bindings
            .declare(Declarations::builtin_bindings(), Declarer::Builtin);
        self.install_policy_bindings(table, refused);
    }

    /// Declares the policy's key bindings on `base` from now on: the configuration's
    /// bindings, which win, and whose Mod (the nested host's under `mod = "auto"`; m2-plan
    /// 3.6) the policy's are written with. The emergency combinations follow the Mod.
    pub(super) fn set_binding_base(&mut self, base: BindingTable) {
        let (table, refused) = self.policy.declarations.bindings.set_base(base);
        self.install_policy_bindings(table, refused);
    }

    /// Gives the key router `table`, and tells the policy process the declarations of its
    /// that were `refused` (FloatingPolicy's are only logged). A declaration whose keys a
    /// default binding of the configuration holds is kokeWM's choice (the switcher's Alt+Tab
    /// before the policy's: m4-plan 12 の 8), logged without a warning; one whose keys the
    /// user configured is warned of. The applications' global shortcuts get their keys anew:
    /// every change of the configuration's, the policy's and the Mod key comes by here.
    fn install_policy_bindings(&mut self, table: BindingTable, refused: Vec<Refused>) {
        let mod_key = table.mod_key();
        let configured = |spec: &str| {
            BindingSpec::parse(spec, mod_key).is_ok_and(|keys| {
                self.config().bindings.entries.iter().any(|entry| {
                    BindingSpec::parse(&entry.keys, mod_key).is_ok_and(|k| k.same_keys(&keys))
                })
            })
        };
        for Refused { spec, reason } in &refused {
            let by_default = matches!(
                reason,
                DeclareError::Refused(BindingRefused::Held(Tier::Config))
            ) && !configured(spec);
            if by_default {
                tracing::info!(spec, %reason, "a default binding takes the keys of the policy's");
            } else {
                tracing::warn!(spec, %reason, "refusing a key binding of the policy");
            }
        }
        self.input.set_bindings(table);
        self.assign_global_shortcuts();
        if self.policy.declarations.bindings.declarer() == Declarer::Policy {
            self.tell_policy_event(bridge::bindings_refused(&refused));
        }
    }

    /// Carries out the policy's binding `id`, which the key router handed over. While the
    /// policy process does not decide (it is away or handed over), a callback it bound does
    /// what FloatingPolicy binds the same keys to, and nothing if it binds them to nothing
    /// (m2-plan 3.5, 3.12).
    pub(super) fn run_policy_binding(&mut self, id: PolicyBindingId) {
        let bindings = &self.policy.declarations.bindings;
        let Some(mut action) = bindings.action(id).cloned() else {
            tracing::debug!(?id, "no binding of the policy has this id");
            return;
        };
        let mut addressee = match bindings.declarer() {
            Declarer::Builtin => Addressee::Fallback,
            Declarer::Policy => Addressee::PrimaryAlone,
        };
        if addressee == Addressee::PrimaryAlone
            && matches!(action, BindingAction::Callback(_))
            && !self.policy.port.primary_decides()
        {
            let Some(stand_in) = bindings.stand_in(id).cloned() else {
                return;
            };
            action = stand_in;
            addressee = Addressee::Fallback;
        }
        match action {
            BindingAction::Focused(action) => {
                let Some(window) = self.windows.focus() else {
                    return;
                };
                self.apply_commands(vec![bridge::on_window(action, window)], PROTOCOL_VERSION);
                self.poll_policy();
            }
            BindingAction::Callback(callback) => {
                let world = self.policy_world();
                let now = self.policy.now();
                let pointer = Some(self.policy_pointer());
                let request = self.policy.port.request_to(
                    addressee,
                    RequestKind::Binding { callback, pointer },
                    &world,
                    now,
                );
                self.policy.awaited.insert(request);
                self.poll_policy();
            }
        }
    }

    /// Hands the policy over to FloatingPolicy, or back to the policy host (the emergency
    /// combination; m2-plan 3.11): meanwhile kokeWM's own declarations apply, and the
    /// host's are kept and declared again when it is handed back (ADR-022 decision 15).
    pub(super) fn toggle_policy_fallback(&mut self) {
        let handed_over = self.policy.port.toggle_fallback();
        tracing::info!(handed_over, "handing the policy over to FloatingPolicy");
        if handed_over {
            self.clear_overlays();
            self.overview_downgraded();
            self.freeze_last_good();
            self.freeze_declared_copy();
            self.policy.declarations.hand_over();
            self.set_builtin_bindings();
        } else if let Some(held) = self.policy.declarations.hand_back() {
            self.declare_held(held);
            // What the host declared while handed over applies now: the declared copy holds
            // it without waiting for another batch (E5's verifier, J-6117).
            self.declared_copy_changed();
        }
        self.decorations_declared();
        if handed_over {
            self.decorations_own_apply(crate::app::ui::last_good::OwnCause::HandOver);
        }
        self.follow_held_policy_ui();
        // Handed back, its pins wait for the windows to show it (their own pins then).
        self.policy.handed_back_to =
            (!handed_over).then(|| self.windows.iter().map(|(id, _)| id).collect());
        // The plain cursor while handed over, the host's cursors again after (J-4653).
        self.follow_policy_cursors();
        // The host heard nothing of the window under the pointer meanwhile.
        if !handed_over {
            self.retell_hover();
        }
        self.follow_policy();
    }

    /// Declares the policy host's sets kept while the policy was handed over.
    fn declare_held(&mut self, held: Held) {
        let Held {
            bindings,
            animation_rules,
            snap_zones,
            groups,
            ui,
            cursors,
            effects,
            simulations,
            overviews,
        } = held;
        self.policy.declarations.declare_effects(effects);
        self.policy.declarations.declare_simulations(simulations);
        self.policy.declarations.declare_overviews(overviews);
        self.policy.declarations.declare_ui(ui);
        self.policy.declarations.declare_cursors(cursors);
        self.policy.declarations.take(
            Setting::Declared(animation_rules),
            Setting::Declared(snap_zones),
        );
        match bindings {
            Some(bindings) => self.set_policy_bindings(bindings),
            None => self.set_builtin_bindings(),
        }
        if let Some(groups) = groups {
            self.declare_groups(groups);
        }
    }

    /// Whether a host speaks for the policy now: one connected and welcomed, not given up
    /// on, the policy not handed over to FloatingPolicy.
    pub(crate) fn policy_host_speaks(&self) -> bool {
        self.policy.port.primary().version().is_some()
            && !self.policy.port.handed_over()
            && !self.policy.given_up
    }

    /// The stage of the contract the host that speaks for the policy now speaks
    /// ([`Self::policy_host_speaks`]); `None`: none speaks.
    pub(crate) fn policy_host_version(&self) -> Option<u32> {
        self.policy
            .port
            .primary()
            .version()
            .filter(|_| self.policy_host_speaks())
    }

    /// The policy host's supervisor gave up on it (it failed too often): kokeWM's own
    /// declarations apply until another host declares its own (ADR-022 decision 15; the
    /// groups stay).
    pub(crate) fn policy_given_up(&mut self) {
        tracing::warn!("kokeWM gave up on the policy host: its own declarations apply");
        self.overview_downgraded();
        self.policy.given_up = true;
        self.freeze_last_good();
        self.freeze_declared_copy();
        self.policy.declarations.give_up();
        self.forget_overview_refusals();
        self.follow_declared_effects();
        self.follow_declared_simulations();
        self.follow_declared_overviews();
        self.set_builtin_bindings();
        self.policy_host_gone();
        self.decorations_declared();
        self.decorations_own_apply(crate::app::ui::last_good::OwnCause::GiveUp);
        self.follow_held_policy_ui();
        self.policy.handed_back_to = None;
        self.follow_policy_cursors();
    }

    /// A policy host was welcomed in `version`: 2 or 3 (kokeWM refuses a host of the first
    /// stage alone, k = 2: J-273). A host of the second stage can neither declare a UI nor
    /// reset one: kokeWM's own applies, the windows' diffs gone (m6-stage3-freeze 2). The
    /// images stay.
    fn policy_welcomed(&mut self, version: u32) {
        self.policy.given_up = false;
        self.policy.connections += 1;
        // The notices told before this host (to the one that went, though a batch it sent
        // before its end was applied after it, or to none) end: it is told once it declares.
        self.policy_host_gone();
        self.decorations_host_welcomed();
        tracing::info!(
            version,
            connections = self.policy.connections,
            resets = self.policy.resets,
            "a policy host was welcomed"
        );
        self.declared_copy_welcomed(version);
        if version < 4 && self.policy.declarations.builtin_effects() {
            tracing::info!(
                version,
                "a policy host before the fourth stage: kokeWM's own effects apply"
            );
        }
        if version < 4 && self.policy.declarations.builtin_simulations() {
            tracing::info!(
                version,
                "a policy host before the fourth stage: the copy's default simulations apply"
            );
        }
        if version < 4 {
            self.forget_overview_refusals();
            self.overview_downgraded();
        }
        if version < 4 && self.policy.declarations.builtin_overviews() {
            tracing::info!(
                version,
                "a policy host before the fourth stage: the copy's default overview modes apply"
            );
        }
        if version < 4 && self.on_the_emergency_path() && self.policy.warned.insert(STAGE_3_AT_ONCE)
        {
            tracing::warn!(
                version,
                "a policy host before the fourth stage and no default tier in kokeWM's copy: \
                 its transitions are at once and no overview mode opens (check that `[policy] \
                 host` in config.toml names no host of an earlier tree; warned once)"
            );
        }
        // The new host knows nothing of the window under the pointer (a session below
        // version 5 is not sent it: `tier::outgoing`).
        self.retell_hover();
        if version >= 3 {
            return;
        }
        self.freeze_last_good();
        self.policy.rebuilds.clear();
        if self.policy.declarations.builtin_ui() {
            tracing::info!("a policy host of the second stage: kokeWM's own UI applies");
            self.decorations_declared();
            self.decorations_own_apply(crate::app::ui::last_good::OwnCause::SecondStage);
            self.follow_held_policy_ui();
            self.policy.handed_back_to = None;
        }
        if self.policy.declarations.builtin_cursors() {
            tracing::info!("a policy host of the second stage: the plain cursor applies");
            self.follow_policy_cursors();
        }
    }

    /// Tells the policy that every modifier is up (an Alt+Tab cycle ends there).
    pub(super) fn modifiers_released(&mut self) {
        self.tell_policy(Change::ModifiersReleased);
        self.poll_policy();
    }

    /// Asks the policy where new window `id` goes, and applies what it decided by now.
    pub(super) fn ask_placement(&mut self, id: WindowId, new: &NewWindow) {
        let world = self.policy_world();
        let now = self.policy.now();
        let pointer = self.policy_pointer();
        let request = self
            .policy
            .port
            .request(bridge::manage(id, new, pointer), &world, now);
        self.policy.managing.insert(request, id);
        self.poll_policy();
    }

    /// Asks the policy whether window `id` is activated, as a client asked with a token of
    /// `claim`, and applies what it decided by now.
    pub(super) fn ask_activation(&mut self, id: WindowId, claim: TokenClaim) {
        let world = self.policy_world();
        let now = self.policy.now();
        let request = self
            .policy
            .port
            .request(bridge::activate(id, claim), &world, now);
        self.policy
            .activating
            .insert(request, (id, Asker::Client(claim)));
        self.poll_policy();
    }

    /// Asks the policy whether window `id` is activated, as the user picked it with a
    /// switcher or in an overview (m4-plan E9, E13, E14), and applies what it decided by now;
    /// an allowed activation goes as a client's does (`app::activation`).
    pub(super) fn ask_picked_activation(
        &mut self,
        id: WindowId,
        picked: Picked,
        mode: Option<koke_policy::contract::OverviewModeId>,
    ) {
        let world = self.policy_world();
        let now = self.policy.now();
        let request =
            self.policy
                .port
                .request(bridge::activate_picked(id, picked, mode), &world, now);
        self.policy
            .activating
            .insert(request, (id, Asker::Picked(picked)));
        self.policy.picked.insert(request);
        self.poll_policy();
    }

    /// Asks the policy whether `output` may show `group` (the user picked it in an overview,
    /// say; m4-stage2-freeze 7.2), and applies what it decided by now: an allowed switch
    /// after the commands along the answer. A newer request for the same output wins over
    /// this one. Nothing is asked while the session is locked.
    #[cfg(test)]
    pub(crate) fn ask_group_switch(
        &mut self,
        output: OutputId,
        group: GroupId,
        cause: GroupSwitchCause,
    ) {
        self.ask_group_switch_in(output, group, cause, None, false);
    }

    /// [`Self::ask_group_switch`] from declared overview mode `mode` (`ActivateGroupRequest`'s
    /// `mode`, version 4; J-6696); the input waits for its answer when `picked` (a mode of
    /// windows asks it: M8 R2 F1-2).
    pub(crate) fn ask_group_switch_in(
        &mut self,
        output: OutputId,
        group: GroupId,
        cause: GroupSwitchCause,
        mode: Option<koke_policy::contract::OverviewModeId>,
        picked: bool,
    ) {
        if self.session_locked() {
            tracing::debug!(
                ?output,
                ?group,
                "no switch of a group while the session is locked"
            );
            return;
        }
        let world = self.policy_world();
        let now = self.policy.now();
        let kind = RequestKind::ActivateGroup {
            output: PolicyOutputId(output.0),
            group,
            cause,
            mode,
        };
        let request = self.policy.port.request(kind, &world, now);
        self.policy
            .switching
            .retain(|_, switch| switch.output != output);
        let switching = &self.policy.switching;
        self.policy
            .picked_switches
            .retain(|request| switching.contains_key(request));
        self.policy
            .switching
            .insert(request, Switch { output, group });
        if picked {
            self.policy.picked_switches.insert(request);
        }
        self.poll_policy();
    }

    /// Sends the policy the request whether `output` may show `group` for `cause`, and
    /// nothing more: the caller keeps the request, whose answer goes to it (a taskbar's commit:
    /// `app::workspaces`), and polls the policy. No other request is dropped for it.
    pub(super) fn request_group_switch(
        &mut self,
        output: OutputId,
        group: GroupId,
        cause: GroupSwitchCause,
    ) -> RequestId {
        let world = self.policy_world();
        let now = self.policy.now();
        let kind = RequestKind::ActivateGroup {
            output: PolicyOutputId(output.0),
            group,
            cause,
            mode: None,
        };
        self.policy.port.request(kind, &world, now)
    }

    /// Tells the policy of `change`, which was made.
    pub(super) fn tell_policy(&mut self, change: Change) {
        let world = self.policy_world();
        if let Some(event) = bridge::event(change, &world) {
            self.notify_policy(event, &world);
        }
    }

    /// Tells the policy of `event`, which needs no window of the world. Returns whether it is on
    /// its way to the policy ([`PolicyPort::notify`]).
    pub(super) fn tell_policy_event(&mut self, event: Event) -> bool {
        let world = self.policy_world();
        self.notify_policy(event, &world)
    }

    fn notify_policy(&mut self, event: Event, world: &World) -> bool {
        #[cfg(test)]
        self.policy.record(&event);
        self.policy.port.notify(event, world)
    }

    /// Follows a change of the windows whose focus was `before`
    /// ([`Self::follow_focus_change`]), and gives the pointer to the surface under it.
    pub(super) fn tell_focus_change(&mut self, before: Option<WindowId>) {
        self.follow_focus_change(before);
        self.refresh_pointer();
    }

    /// Tells the policy of the window focus if it is no longer `before` (the next motion
    /// within an unfocused window under the pointer is told then: `app::input::hover`), and
    /// gives the keyboard to what holds it now. The windows may have changed under the pointer
    /// too: that is the caller's.
    pub(super) fn follow_focus_change(&mut self, before: Option<WindowId>) {
        let now = self.windows.focus();
        if now != before {
            self.decoration_focus(before, now);
            self.tell_policy(Change::Focus(now));
            self.hover_focus_changed();
        }
        self.follow_focus();
    }

    /// Applies what the policy decided by now, and what it decides on the events that
    /// makes, for [`MAX_ROUNDS`] rounds at most.
    pub(super) fn poll_policy(&mut self) {
        self.note_policy_connection();
        for _ in 0..MAX_ROUNDS {
            let mut decided = Vec::new();
            let now = self.policy.now();
            self.policy.port.poll(now, &mut decided);
            if decided.is_empty() {
                break;
            }
            for decision in decided {
                self.apply_decision(decision);
            }
        }
        self.note_policy_connection();
        #[cfg(test)]
        if let Err(e) = self.windows.verify_invariants() {
            panic!("{e}");
        }
    }

    /// The host is gone (its connection ended, a next one was welcomed, or GiveUp): the
    /// decorations' notices end, and the lines of its messages held back are told (J-5088 (1)).
    fn policy_host_gone(&mut self) {
        self.policy.shaders.connection_ended();
        self.policy.declarations.host_gone();
        self.decorations_host_gone();
    }

    /// The host's connection that was open ended (its process's exit, its close, or kokeWM's
    /// cut for a missed ping or a malformed message): the decorations' notices end with the
    /// host. Noted before a poll applies what a next host decided, and after the cuts in it.
    fn note_policy_connection(&mut self) {
        let open = self.policy.port.primary().connection();
        if self.policy.connection.is_some() && self.policy.connection != open {
            self.policy_host_gone();
            self.overview_connection_changed();
        }
        self.policy.connection = open;
    }

    /// The host's connection open now, if one is (a declared overview mode's Custom requests
    /// are to it).
    pub(super) fn policy_connection(&self) -> Option<ConnectionId> {
        self.policy.port.primary().connection()
    }

    fn apply_decision(&mut self, decision: Decision) {
        match decision {
            Decision::Reply {
                id,
                reply,
                along,
                host,
            } => {
                let version = host.map_or(PROTOCOL_VERSION, |h| h.version);
                let (reply, along) = self.within_version(reply, along, version);
                let along = Along {
                    commands: along,
                    version,
                    seq: host.map(|h| h.seq),
                };
                self.answered(id, reply, along);
            }
            Decision::Commands { commands, version } => self.apply_commands(commands, version),
            Decision::Held { commands, version } => {
                let world = self.policy_world();
                let mut declared = bundle::check(commands, &world, version).declared;
                self.effects_first_declared(&declared.effects);
                let PolicyLink {
                    declarations,
                    images,
                    shaders,
                    ..
                } = &mut self.policy;
                // G6 (J-7230; CXR2-3): the UI commands that fill with a shader the connection
                // does not know as a UI fill's are refused as while the host speaks.
                let (ui, fills_refused) = declarations::ui::fills_known(&declared.ui, &*shaders);
                if !fills_refused.is_empty() {
                    tracing::debug!(
                        refused = fills_refused.len(),
                        "refusing UI declarations the host sent while it was handed over: \
                         their shader fills"
                    );
                }
                declared.ui = ui;
                let effects = WithShaders {
                    programs: &FxCompiles,
                    shaders,
                };
                let programs = declarations::Programs {
                    effects: &effects,
                    simulations: &FxSimulates,
                    overviews: &SceneChecks,
                };
                if version >= 4 && !declared.simulations.is_empty() {
                    declarations.fourth_stage_declared();
                }
                if version >= 4 && !declared.overviews.is_empty() {
                    declarations.fourth_stage_declared_overview_modes();
                }
                declarations.hold(declared, &world, images, programs);
                self.follow_held_policy_ui();
                self.follow_held_policy_cursors();
            }
            Decision::Dropped { seq } => self.answer_dropped(Some(seq)),
            Decision::Welcomed { version } => self.policy_welcomed(version),
            Decision::Resynced => self.decorations_host_resynced(),
            Decision::Image(image) => self.policy_image_declared(image),
            Decision::Shader(shader) => self.policy_shader_declared(shader),
        }
    }

    /// The policy answered request `id` with `reply`, and decided `along` with it.
    fn answered(&mut self, id: RequestId, reply: Reply, along: Along) {
        if self.policy.awaited.remove(&id) {
            match reply {
                Reply::Commands(commands) => {
                    let Along {
                        commands: mut batch,
                        version,
                        ..
                    } = along;
                    batch.extend(commands);
                    self.apply_commands(batch, version);
                }
                _ => tracing::warn!("the policy answered a binding with no commands"),
            }
            return;
        }
        if let Some((window, asker)) = self.policy.activating.remove(&id) {
            self.policy.picked.remove(&id);
            // Only the answer to the user's pick is the overview's: a client's activation of
            // the same window, asked meanwhile, is not (W8-R2#6).
            let picked = matches!(asker, Asker::Picked(_));
            match reply {
                Reply::Allow(allowed) => {
                    // The activation first: a mode that gives the keyboard back at the answer
                    // gives it to the window activated, not to the one focused before it.
                    self.activation_answered(window, allowed, along, asker);
                    if picked {
                        self.overview_answered(Asked::Window(window), allowed);
                    }
                }
                _ => {
                    // As a refusal (judgment-log 142.10): the overview's choice closes back and
                    // a mode that waits for the answer gives the keyboard back.
                    tracing::warn!("the policy answered an activation with no verdict");
                    if picked {
                        self.overview_answered(Asked::Window(window), false);
                    }
                }
            }
            return;
        }
        if let Some(switch) = self.policy.switching.remove(&id) {
            self.policy.picked_switches.remove(&id);
            match reply {
                Reply::ActivateGroup(reply) => self.group_switch_answered(switch, reply, along),
                _ => {
                    tracing::warn!("the policy answered a switch of a group with no verdict");
                    let Switch { output, group } = switch;
                    let group = crate::wm::groups::GroupId(group.0);
                    self.overview_answered(Asked::Group(output, group), false);
                    self.overview_group_answered(output, group, false);
                }
            }
            return;
        }
        if let Some(ask) = self.workspaces.take_ask(id) {
            self.workspace_switch_answered(ask, reply, along);
            return;
        }
        if let Some(asked) = self.policy.taskbar.answered(id) {
            self.taskbar_answered(asked, reply, along);
            return;
        }
        // A reply for no window waited on: the window went (or a newer switch of the same
        // output's group asked again, or a newer request of a taskbar).
        let Some(window) = self.policy.managing.remove(&id) else {
            self.answer_dropped(along.seq);
            return;
        };
        self.apply_along(along);
        let placement = match reply {
            Reply::Manage(reply) => {
                let world = self.policy_world();
                let parent = self.windows.parent(window);
                let beside = parent.and_then(|parent| self.windows.output_of(parent));
                match check::manage(reply, beside.map(bridge::policy_output), &world) {
                    Ok(checked) => bridge::placement(checked, self.policy.declarations.effects())
                        .inspect_err(|e| {
                            tracing::warn!(%e, "cannot place a new window there");
                        })
                        .ok(),
                    Err(e) => {
                        tracing::warn!(%e, "refusing the policy's placement of a window");
                        None
                    }
                }
            }
            _ => {
                tracing::warn!("the policy answered a new window with no placement");
                None
            }
        };
        self.placement_decided(window, placement);
    }

    /// The policy answered whether an output may show a group (m4-stage2-freeze 7.2). If the
    /// output or the group went before the answer came, the answer is dropped with the
    /// commands along it. Otherwise those commands apply first; an allowed switch then happens
    /// if they left the output there and the group for it (else the answer is dropped).
    fn group_switch_answered(&mut self, switch: Switch, reply: ActivateGroupReply, along: Along) {
        let (output, group) = (switch.output, switch.group);
        let switched = self.apply_group_switch(switch, reply, along, SwitchOrigin::Overview);
        // An overview mode that asked for it (the cube) closes as it went.
        self.overview_group_answered(output, crate::wm::groups::GroupId(group.0), switched);
    }

    /// Applies the policy's answer to the switch of an output's group that `origin` asked for
    /// (see [`Self::group_switch_answered`]); whether the output switched.
    pub(super) fn apply_group_switch(
        &mut self,
        switch: Switch,
        reply: ActivateGroupReply,
        along: Along,
        origin: SwitchOrigin,
    ) -> bool {
        let seq = along.seq;
        let Switch { output, group } = switch;
        let answered = (origin == SwitchOrigin::Overview)
            .then_some(Asked::Group(output, crate::wm::groups::GroupId(group.0)));
        let switched = Command::ActivateGroup {
            output: PolicyOutputId(output.0),
            group,
            transition: reply.transition,
        };
        let world = self.policy_world();
        if let Err(e) = check::command(switched.clone(), &world) {
            tracing::debug!(%e, "the switch's group or output went before the answer came");
            if let Some(answered) = answered {
                self.overview_answered(answered, false);
            }
            self.answer_dropped(seq);
            return false;
        }
        if !reply.allow {
            if let Some(answered) = answered {
                self.overview_answered(answered, false);
            }
            self.apply_along(along);
            return false;
        }
        let Along {
            commands, version, ..
        } = along;
        let staged = bundle::check(commands.clone(), &world, version);
        let mut after = world;
        if let Some(groups) = &staged.declared.groups {
            after.groups.clone_from(groups);
        }
        match check::command(switched.clone(), &after) {
            Ok(_) => {
                let mut batch = commands;
                batch.push(switched);
                self.apply_commands(batch, version);
                // The switch first: a mode that gives the keyboard back at the answer gives it
                // to the window the switch leaves focused (J-10736's order; M8 R2 F1-2), and a
                // window a send with `follow` took from the focus has it back before that, so
                // that a window left shown in no group is not entered first (W8-R2#7).
                if let Some(answered) = answered {
                    if let Asked::Group(output, group) = answered {
                        self.declared_follow_answered(output, group, true);
                    }
                    self.overview_answered(answered, true);
                }
                true
            }
            Err(e) => {
                tracing::debug!(%e, "the commands along the answer took the switch's group away");
                if let Some(answered) = answered {
                    self.overview_answered(answered, false);
                }
                self.apply_commands(commands, version);
                self.answer_dropped(seq);
                false
            }
        }
    }

    /// Applies the commands decided along an answer kokeWM takes.
    pub(super) fn apply_along(&mut self, along: Along) {
        if !along.commands.is_empty() {
            self.apply_commands(along.commands, along.version);
        }
    }

    /// kokeWM dropped the policy host's answer to its request `seq` (and the commands along
    /// it): it is told (version 2 has the event). Nothing for FloatingPolicy's answers.
    pub(super) fn answer_dropped(&mut self, seq: Option<u64>) {
        if let Some(seq) = seq {
            self.tell_policy_event(Event::AnswerDropped { seq });
        }
    }

    /// Applies the policy's `commands`, decided in a session of `version`, as one batch
    /// (see the module documentation).
    pub(super) fn apply_commands(&mut self, commands: Vec<Command>, version: u32) {
        self.apply_commands_then(commands, version, Vec::new());
    }

    /// [`Self::apply_commands`], with `then` (kokeWM's own) after the commands, in the same
    /// batch.
    pub(super) fn apply_commands_then(
        &mut self,
        commands: Vec<Command>,
        version: u32,
        then: Vec<Effect>,
    ) {
        let world = self.policy_world();
        let names: Vec<&'static str> = commands.iter().map(Command::name).collect();
        let resets: Vec<usize> = commands
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c, Command::ResetDeclarations))
            .map(|(at, _)| at)
            .collect();
        let bundle = bundle::check(commands, &world, version);
        self.effects_first_declared(&bundle.declared.effects);
        let resets_taken = resets
            .iter()
            .any(|at| !bundle.refused.iter().any(|(refused, _)| refused == at));
        if resets_taken {
            self.policy.resets += 1;
            tracing::info!(
                connections = self.policy.connections,
                resets = self.policy.resets,
                "the policy host reset its declarations"
            );
        }
        for (at, why) in &bundle.refused {
            match why {
                Rejected::NotInVersion { needs, chosen } => {
                    self.warn_not_in_version(names[*at], *needs, *chosen);
                }
                why => tracing::debug!(%why, "refusing a policy command"),
            }
        }
        let mut refused = bundle.declarations_refused();
        let bundle::Bundle {
            commands,
            declared,
            moves,
            overlays,
            ..
        } = bundle;
        let fourth_stage = version >= 4 && !self.policy.given_up;
        let PolicyLink {
            declarations,
            images,
            shaders,
            ..
        } = &mut self.policy;
        if fourth_stage && !declared.simulations.is_empty() {
            declarations.fourth_stage_declared();
        }
        if fourth_stage && !declared.overviews.is_empty() {
            declarations.fourth_stage_declared_overview_modes();
        }
        // G6 (J-7230): the UI commands that fill with a shader the connection does not know
        // as a UI fill's are refused before the UI takes the batch.
        let (ui_changes, fills_refused) = declarations::ui::fills_known(&declared.ui, &*shaders);
        refused.extend(fills_refused);
        let ui = declarations.take_ui(
            &ui_changes,
            &world,
            images,
            self.ui.notices(),
            self.clock.now(),
        );
        let cursors = declarations.take_cursors(&declared.cursors, images);
        let effects = declarations.take_effects(
            &declared.effects,
            &WithShaders {
                programs: &FxCompiles,
                shaders,
            },
        );
        let simulations = declarations.take_simulations(&declared.simulations, &FxSimulates);
        let overviews = declarations.take_overviews(&declared.overviews, &SceneChecks);
        let rules_declared = !matches!(declared.animation_rules, Setting::Kept);
        if ui.changed {
            tracing::debug!("the policy's UI changed");
            // G6 (CX3-4): the copy keeps the shaders the UI's fills name.
            self.declared_copy_changed();
            if self.policy.handed_back_to.is_none() {
                // The UI is the windows' to pin.
                self.policy.held_ui_pins.clear();
            } else {
                // The UI handed back, its windows not showing it yet: what it names now
                // stays pinned (CP-M6-R R5-1).
                self.follow_held_policy_ui();
            }
            self.decorations_batch(&ui.patched);
            self.decorations_batch_changed();
        } else if declared
            .ui
            .iter()
            .any(|c| matches!(c, UiChange::Reset | UiChange::Declare { .. }))
        {
            // The same declarations again (a next host's): it declared all the same. Patches
            // alone declare nothing (J-4778 (1)).
            self.decorations_host_declared();
        }
        if !ui.changed {
            self.decorations_made_again(&ui.patched);
        }
        self.decorations_answered(&ui.answers);
        if cursors.changed {
            self.follow_policy_cursors();
        }
        // The UI's and the cursors' refusals name their commands' places in the batch; the
        // others, their items' places in their declarations.
        refused.extend(ui.refused);
        refused.extend(cursors.refused);
        refused.extend(effects.refused);
        refused.extend(simulations.refused);
        self.overviews_batch(&declared.overviews, &overviews.refused);
        refused.extend(overviews.refused);
        match declared.bindings {
            Setting::Kept => {}
            Setting::Builtin => self.set_builtin_bindings(),
            Setting::Declared(bindings) => self.set_policy_bindings(bindings),
        }
        self.policy
            .declarations
            .take(declared.animation_rules, declared.snap_zones);
        if effects.changed || rules_declared || simulations.changed || overviews.changed {
            self.declared_copy_changed();
        }
        // The batch's commands that follow may name the effects it declared.
        self.follow_declared_effects();
        self.follow_declared_simulations();
        self.follow_declared_overviews();
        if resets_taken && self.policy_host_speaks() {
            // The final freeze's A2: the shaders no declaration names leave the connection.
            self.forget_unnamed_policy_shaders();
        }
        if version >= 4 && resets_taken {
            self.warn_without_default_package();
        }
        let groups_declared = declared.groups.is_some();
        if let Some(groups) = declared.groups {
            self.windows
                .declare_groups(groups.into_iter().map(bridge::group_spec).collect());
        }
        let restored = self.restored_groups(resets_taken);
        let effects = commands
            .into_iter()
            .flat_map(|command| {
                bridge::effects(command, self.policy.declarations.effects())
                    .inspect_err(|e| tracing::warn!(%e, "cannot apply a policy command"))
                    .unwrap_or_default()
            })
            .chain(moves.into_iter().map(bridge::group_move))
            .chain(restored.iter().map(RestoredGroup::effect))
            .chain(then)
            .collect();
        self.apply_batch(effects);
        self.groups_restored(&restored);
        self.forget_gone_switches();
        if groups_declared {
            self.overview_groups_changed();
        }
        refused.extend(self.show_overlays(overlays));
        if !refused.is_empty() {
            self.tell_policy_event(Event::DeclarationsRefused(refused));
        }
    }

    /// Forgets the switches of groups the policy was asked about whose output went or whose
    /// group is no longer that output's, as the batch or the outputs left them: their answers
    /// are dropped when they come, even if a later batch declares the group again
    /// (m4-stage2-freeze 7.2; CP-M4-2 K4-4). An overview mode that asked for one learns of it
    /// as of a refusal, and turns back.
    pub(super) fn forget_gone_switches(&mut self) {
        if self.policy.switching.is_empty() {
            return;
        }
        let world = self.policy_world();
        let mut forgotten = Vec::new();
        self.policy.switching.retain(|_, switch| {
            let asked = Command::ActivateGroup {
                output: PolicyOutputId(switch.output.0),
                group: switch.group,
                transition: None,
            };
            let kept = check::command(asked, &world).is_ok();
            if !kept {
                forgotten.push((switch.output, crate::wm::groups::GroupId(switch.group.0)));
            }
            kept
        });
        let switching = &self.policy.switching;
        self.policy
            .picked_switches
            .retain(|request| switching.contains_key(request));
        for (output, group) in forgotten {
            self.overview_answered(Asked::Group(output, group), false);
            self.overview_group_answered(output, group, false);
        }
    }

    /// The policy declared `groups`: the windows and outputs move for every group to be a
    /// declared one, as one batch.
    fn declare_groups(&mut self, groups: Vec<GroupDecl>) {
        self.windows
            .declare_groups(groups.iter().cloned().map(bridge::group_spec).collect());
        let world = self.policy_world();
        let restored = self.restored_groups(true);
        let effects = groups::moves(&world)
            .into_iter()
            .map(bridge::group_move)
            .chain(restored.iter().map(RestoredGroup::effect))
            .collect();
        self.apply_batch(effects);
        self.groups_restored(&restored);
        self.overview_groups_changed();
    }

    /// Moves the windows and outputs for every group to be a declared one, after the outputs
    /// changed (an output that came shows the first of its groups: J-729, J-743).
    pub(super) fn follow_groups(&mut self) {
        let world = self.policy_world();
        let moves = groups::moves(&world);
        if !moves.is_empty() {
            self.apply_batch(moves.into_iter().map(bridge::group_move).collect());
        }
    }

    /// Warns once of each kind of command or part of an answer (`name`) a session's
    /// version refused.
    fn warn_not_in_version(&mut self, name: &'static str, needs: u32, chosen: u32) {
        if self.policy.warned.insert(name) {
            tracing::warn!(
                command = name,
                needs,
                chosen,
                "refusing a command of a later version than the policy's session (warned once)"
            );
        }
    }

    /// The policy's effects of version 4 in a batch go to the declared set (E5) and fx runs
    /// those a transition names (E2); until the default package is declared (E4), kokeWM's
    /// built-in effects animate the rest. Said once a kokeWM, when a batch first declares one
    /// (a batch held while the user handed the policy over too).
    fn effects_first_declared(&mut self, effects: &[EffectChange]) {
        let declared = effects
            .iter()
            .filter(|change| matches!(change, EffectChange::Declare { .. }))
            .count();
        if declared > 0 && self.policy.warned.insert(EFFECTS_FIRST_DECLARED) {
            tracing::info!(
                declared,
                "the policy declared effects of version 4: kokeWM runs those its transitions \
                 name, and its built-in effects animate the rest (said once)"
            );
        }
    }

    /// `reply` and the commands `along` it without what a session of `version` does not
    /// have: a host of the first stage sends neither commands along an answer nor a new
    /// window's opening or group (ADR-022 decision 2; CP-M4-2 K4-6), and one of the second
    /// or third no transition that names a declared effect (version 4's `user_effect`; its
    /// built-in effect stands in), and one below the sixth no new window's tiled edges. Each
    /// kind is warned of once; the rest of the answer applies.
    fn within_version(
        &mut self,
        mut reply: Reply,
        mut along: Vec<Command>,
        version: u32,
    ) -> (Reply, Vec<Command>) {
        if version < 6
            && let Reply::Manage(manage) = &mut reply
            && !std::mem::take(&mut manage.tiled).is_none()
        {
            self.warn_not_in_version("ManageReply.tiled", 6, version);
        }
        if version >= 4 {
            return (reply, along);
        }
        if version >= 2 {
            let spec = match &mut reply {
                Reply::Manage(manage) => manage.open.as_mut(),
                Reply::ActivateGroup(switch) => switch.transition.as_mut(),
                Reply::Commands(_) | Reply::Allow(_) => None,
            };
            if spec.and_then(|spec| spec.user_effect.take()).is_some() {
                self.warn_not_in_version("AnimationSpec.user_effect", 4, version);
            }
            return (reply, along);
        }
        if !along.is_empty() {
            self.warn_not_in_version("Answer.along", 2, version);
            along.clear();
        }
        if let Reply::Manage(manage) = &mut reply {
            if manage.open.take().is_some() {
                self.warn_not_in_version("ManageReply.open", 2, version);
            }
            if manage.group.take().is_some() {
                self.warn_not_in_version("ManageReply.group", 2, version);
            }
        }
        (reply, along)
    }

    /// How a window opens, closes, is minimized, restored or put in a size state by its
    /// client, as the policy's rules of `trigger` choose (`koke_policy::transition`; the rules
    /// come before kokeWM's configuration). The close takes it (`app::windows::closing`).
    pub(crate) fn transition_by_rules(
        &mut self,
        trigger: koke_policy::contract::AnimationTrigger,
        id: WindowId,
    ) -> TransitionChoice {
        bridge::transition_choice(self.chosen_by_rules(trigger, id))
    }

    /// [`Self::transition_by_rules`] in koke-policy's terms (with the declared effect a rule
    /// names: the closing commit freezes it, `app::windows::closing`).
    pub(crate) fn chosen_by_rules(
        &mut self,
        trigger: koke_policy::contract::AnimationTrigger,
        id: WindowId,
    ) -> transition::Chosen {
        let (rules, _) = self.transition_declarations();
        if !rules.iter().any(|rule| rule.trigger == trigger) {
            return transition::Chosen::Configured;
        }
        let world = self.policy_world();
        let window = bridge::policy_window(id);
        let Some(info) = world.windows.iter().find(|w| w.id == window) else {
            return transition::Chosen::Configured;
        };
        let (rules, declared) = self.transition_declarations();
        transition::by_rules(trigger, info, rules, declared)
    }

    /// How an output's group switch animates as the policy's rules choose (trigger
    /// GROUP_SWITCH, version 4): the first such rule for every window (no match, or one that
    /// matches any app and role). A rule for some windows does not choose a switch, which
    /// moves a whole group (J-6132).
    pub(crate) fn group_switch_by_rules(&self) -> TransitionChoice {
        let every_window =
            |m: &koke_policy::contract::WindowMatch| m.app_id.is_empty() && m.roles.is_empty();
        let (rules, declared) = self.transition_declarations();
        let spec = rules
            .iter()
            .find(|rule| {
                rule.trigger == koke_policy::contract::AnimationTrigger::GroupSwitch
                    && rule.window_match.as_ref().is_none_or(every_window)
            })
            .map(|rule| &rule.spec);
        bridge::transition_choice(transition::by_command(spec, declared))
    }
}

/// The UI's ways back to the policy and its images (version 3; m6-stage3-freeze 1.1, 2).
impl State {
    /// The policy host declared `image`: the store keeps it, or the host is told why not.
    fn policy_image_declared(&mut self, image: DeclareImage) {
        if let Err(refused) = self.policy.images.declare(image) {
            tracing::debug!(%refused, "refusing an image the policy declared");
            self.tell_policy_event(Event::DeclarationsRefused(vec![refused.told()]));
        }
    }

    /// Once a loop, before the clients are flushed: the store lets go of the images past its
    /// budget, and the host is told of every image it let go of since the last time (a
    /// session of version 2 is not: `koke_policy::tier`).
    pub(crate) fn trim_policy_images(&mut self) {
        if let Some(evicted) = self.policy.images.trim() {
            self.tell_policy_event(evicted);
        }
    }

    /// The user clicked `node` of the decoration `slot` draws for `window` with `button`
    /// (`BTN_LEFT`, `BTN_RIGHT` or `BTN_MIDDLE`; another button is not told), pressed on the
    /// slot's declaration of `revision` (`app::ui::pointer`): the policy is told, with that
    /// revision even when the slot was declared again since (the host passes an event of
    /// another revision than its current one to no callback; ADR-031 decision 44, E2-2).
    /// Nothing for a slot the policy does not declare now (kokeWM's own decoration's buttons
    /// are kokeWM's).
    pub(crate) fn tell_ui_click(
        &mut self,
        slot: UiSlotId,
        window: WindowId,
        node: UiNodeId,
        button: u32,
        revision: u32,
    ) {
        if !UI_BUTTONS.contains(&button) {
            return;
        }
        if self.ui_revision(slot).is_none() {
            tracing::debug!(?slot, "a click on a slot the policy does not declare");
            return;
        }
        self.tell_policy_event(Event::Ui(UiEvent {
            slot,
            window: bridge::policy_window(window),
            node,
            kind: UiEventKind::Click,
            button,
            revision,
        }));
    }

    /// `window`'s decoration of `slot` needs the policy's rebuild for the values `atoms` of
    /// the slot's rebuild atoms (ADR-031; m6-plan 4.3a, the rebuild): the policy is told, and
    /// the number its answer names is returned (`None`: the slot is not declared). Each notice
    /// of a window and slot has a new number (wrapping: only equality counts).
    pub(crate) fn tell_ui_state(
        &mut self,
        slot: UiSlotId,
        window: WindowId,
        atoms: Vec<bool>,
    ) -> Option<u32> {
        let revision = self.ui_revision(slot)?;
        let window = bridge::policy_window(window);
        let rebuild_id = self
            .policy
            .rebuilds
            .entry((slot, window))
            .and_modify(|id| *id = id.wrapping_add(1))
            .or_insert(1);
        let rebuild_id = *rebuild_id;
        self.tell_policy_event(Event::UiState(UiStateNotice {
            slot,
            window,
            atoms,
            revision,
            rebuild_id,
        }));
        Some(rebuild_id)
    }

    /// The revision of the policy's current declaration of `slot`.
    fn ui_revision(&self, slot: UiSlotId) -> Option<u32> {
        self.policy
            .declarations
            .ui()
            .slots()
            .find(|(id, _, _)| *id == slot)
            .map(|(_, revision, _)| revision)
    }

    /// The UI the policy declared (none: kokeWM's own).
    pub(crate) fn policy_ui(&self) -> &koke_policy::ui::UiDeclarations {
        self.policy.declarations.ui()
    }

    /// kokeWM restores `ui` (its copy's now stage, `app::ui::last_good`; `None`: none) as
    /// the policy's declarations, its stages' `images` declared first.
    pub(crate) fn restore_policy_ui(
        &mut self,
        images: Vec<koke_policy::contract::DeclareImage>,
        ui: Option<koke_policy::ui::UiDeclarations>,
    ) {
        self.restore_policy_images(images);
        if let Some(ui) = ui {
            self.policy.declarations.declare_ui(ui);
        }
    }

    /// Declares `images` of kokeWM's copy of the policy's UI in the policy's store.
    pub(crate) fn restore_policy_images(
        &mut self,
        images: impl IntoIterator<Item = koke_policy::contract::DeclareImage>,
    ) {
        for image in images {
            if let Err(e) = self.policy.images.declare(image) {
                tracing::warn!(%e, "an image of kokeWM's copy of the policy's UI is not taken");
            }
        }
    }

    /// What kokeWM's copy of the policy's UI is made of: its declarations and its images.
    pub(crate) fn policy_copy_source(
        &self,
    ) -> crate::app::ui::last_good::Declared<'_, ImageTexture> {
        crate::app::ui::last_good::Declared {
            ui: self.policy.declarations.ui(),
            images: &self.policy.images,
        }
    }

    /// Pins the images of `keys` in the policy's store, all of them (`None`: one is not
    /// held): a decoration's live trees name them (`app::ui::drive`).
    pub(crate) fn pin_policy_images<'k>(
        &mut self,
        keys: impl IntoIterator<Item = &'k [u8]>,
    ) -> Option<images::ImagePins> {
        self.policy.images.pin(keys).ok()
    }

    /// The policy's UI that no window may show pins its images, each slot's and each
    /// window's instance of it apart (one that names an image the store does not hold pins
    /// nothing), as the kept cursors do (J-4698; C34's verifier): the UI kept while the policy
    /// is handed over, and the one handed back until each window it waits for shows what it
    /// takes of it or went (`PolicyLink::follow_handed_back_ui`; its windows lay it out, and
    /// pin it themselves as they publish it); a batch that changes the UI meanwhile pins
    /// what it names then (CP-M6-R R5-1, J-4889's (a)). An image only that UI names is not
    /// let go of (the host, told of the eviction, would have no reason to name it again).
    fn follow_held_policy_ui(&mut self) {
        let declarations = &self.policy.declarations;
        let ui = declarations.held_ui().unwrap_or(declarations.ui());
        // A slot's keys are its check's (J-4896); a window's instance is checked here.
        let slots: Vec<Vec<Vec<u8>>> = ui
            .slots()
            .map(|(slot, _, _)| ui.images_of(slot).to_vec())
            .collect();
        let instances: Vec<UiDecoration> = ui
            .slots()
            .flat_map(|(slot, _, _)| {
                ui.diffs_of(slot)
                    .filter_map(move |window| ui.instance(slot, window).cloned())
            })
            .collect();
        let windows = instances.into_iter().map(|decoration| {
            koke_policy::ui::check::decoration(decoration)
                .map(|checked| checked.images)
                .unwrap_or_default()
        });
        let mut pins = Vec::new();
        for keys in slots.into_iter().chain(windows) {
            if keys.is_empty() {
                continue;
            }
            pins.extend(self.pin_policy_images(keys.iter().map(Vec::as_slice)));
        }
        self.policy.held_ui_pins = pins;
    }
}
