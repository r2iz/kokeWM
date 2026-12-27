// SPDX-License-Identifier: GPL-3.0-or-later
//! F's ten losses with users' shaders drawing (m7-plan 4.7, 4.10, G4, G6), in the headless
//! mode on the real GPU: a window effect that draws `solid.frag` and the policy's decoration
//! (declared as a host declares it, so drawn on the product's UI path) whose two nodes users'
//! UI fills fill (a cached one, koke-render's `fill.frag`, and one that reads the backdrop,
//! `ui_fill.frag`), the shaders checked by a checker of the test's own and their pipelines'
//! blobs made in the test's process (kokeWM's helper process stands outside the test:
//! [`Helper`]). Ten injected losses: the first four come at the four points of a build (G4;
//! CX2-5), through the hooks koke-render's `user_pipelines` tests use: after a build starts
//! (`hook_builds`), before its completion notice, while the main thread waits for it, and just
//! before its adoption (`set_after_build`, then `set_after_send`); the other six while the shaders draw. After each
//! the device is rebuilt (one device left), the new generation's table asks the kept blobs
//! again (no compile), every shader draws again in the new generation, nothing is refused or
//! quarantined, and at rest the census is back to its baseline (`testkit::ledger`).
//!
//! The session keeps its trial markers (a directory of the test's own), and the shaders are
//! proven on its own clock after the warm-up (the effect draws with no heavy path): a loss
//! after a proof quarantines nothing (ADR-027 decision 13; a loss during an open trial does, by
//! design, which the L2 tests pin). Every submission is a frame of the session's one small
//! output (320x240) with shaders of a few instructions: far under the 200 ms line.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use koke_geom::Point;
use koke_gpu::census_keys::DEVICES;
use koke_gpu::testing::{GpuTestEnv, hook_builds};
use koke_gpu::{DeviceEpoch, DeviceOptions, GpuDevice, PipelineBuilder, Validation};
use koke_policy::contract::ui::{
    UiContent, UiDecoration, UiDirection, UiFill, UiInsets, UiLength, UiNode, UiNodeId,
    UiShaderFill, UiSlotKind, UiStyle,
};
use koke_policy::contract::{
    Command, DeclareEffect, DeclareShader, EffectShader, ShaderKind as WireKind, UiDeclare,
    UiSlotId, WindowMatch,
};
use koke_policy::shader::ShaderKey as WireKey;
use koke_render::{UserPipelineKey, ValidatedSpirv};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use koke_time::{Clock as _, MonoTime};
use koke_timing::MAX_SIM_ADVANCE;
use sha2::{Digest as _, Sha256};

use super::losses::{
    BentGhost, LONG, Untimed, all_built, count, expect_back, iterate_until, losses, still_census,
    window_ids,
};
use super::{Session, WINDOW};
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::app::ipc::IpcTarget as _;
use crate::app::ipc::shaders::ShaderStatus;
use crate::app::policy::bridge::Effect;
use crate::app::recovery::{RealLoss, Recovery, RecoveryLimits, RecoveryPolicy};
use crate::app::shaders::checker::{CheckJob, CheckResult, CheckSink as _, Submitted as Checked};
use crate::app::shaders::declared::{CheckQueue, DeclaredShaders, Inbox};
use crate::app::shaders::pipeline_maker::{Made, MadeSink as _, MakeJob, Submitted};
use crate::app::shaders::pipelines::{BlobMaker, MadeInbox, ShaderPipelines};
use crate::app::shaders::recheck::{CheckedShader, Outcome};
use crate::app::shaders::source::{Sha256Key, ShaderKey};
use crate::app::stop::Stop;
use crate::app::transitions::{AnimationCurve, RuleTiming, TransitionChoice, TransitionTarget};
use crate::app::trial::{BuildId, TrialPlace, TrialState, Trials};
use crate::testkit::client::{DecorationMode, ShmContents, TestClient};
use crate::testkit::ledger::Ledger;
use crate::testkit::user_shaders::CUT;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The window effect's shader: one opaque magenta (kokewm-core's shader test data).
const SOLID: &[u8] = include_bytes!("../../shaders/testdata/solid.frag.spv");
/// A cached UI fill (koke-render's test data: `p[0]`, or `p[1]` while hovered).
pub(super) const FILL: &[u8] =
    include_bytes!("../../../../../koke-render/tests/gpu_tests/user/fill.frag.spv");
/// A UI fill that reads the backdrop at binding 1 (kokewm-core's shader test data).
pub(super) const BACKDROP: &[u8] = include_bytes!("../../shaders/testdata/ui_fill.frag.spv");

/// The declared effect that draws the window with `SOLID` (the SDK's fade sample, run on a
/// minimize: [`effect_naming`]).
const EFFECT: u32 = 2;
/// The trial markers' build.
const BUILD: &str = "a1b2c3d4e5f6-000000000000-111111111111";
/// The losses after the warm-up.
const LOSSES: usize = 10;
/// The decoration's bar, logical px.
pub(super) const BAR: i32 = 16;

/// A session of one output (320x240 at 60 Hz) that takes losses back to back, with one client.
/// One output: a frame that draws users' shaders makes its scene's blank texture (a pixel,
/// koke-render's `blank_texture`) once, and a fill's redraw queued on the renderer is drawn by
/// whichever output's frame comes first (CX15-4), so that with two outputs the census at rest
/// would hold one blank or two, by the order of the frames after a rebuild.
fn session(env: &GpuTestEnv) -> (Session, TestClient) {
    let mut s = Session::start_with(
        env,
        "320x240@60",
        ValidationMode::Fatal,
        &["--debug-allow-gpu-lost"],
    );
    s.app.recovery = Recovery::new(RecoveryPolicy {
        limits: RecoveryLimits {
            window: Duration::from_millis(1),
            ..RecoveryLimits::DEBUG
        },
        real_loss: RealLoss::Exit,
    });
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    (s, client)
}

/// The declaration of a shader of `kind` of the words `spirv`.
pub(super) fn declaration(kind: WireKind, spirv: &[u8]) -> DeclareShader {
    let key = WireKey::of(1, kind.wire_value(), spirv, &Sha256Key);
    DeclareShader {
        key: key.as_bytes().to_vec(),
        abi: 1,
        kind: Ok(kind),
        spirv: spirv.to_vec(),
    }
}

pub(super) fn key_of(declared: &DeclareShader) -> ShaderKey {
    ShaderKey(declared.key.as_slice().try_into().expect("32 bytes"))
}

/// The tests' checker: each shader is ready at once, its declared words its checked words
/// (they are committed test shaders within the bounds).
pub(super) struct Checks(pub(super) Arc<Inbox>);

impl CheckQueue for Checks {
    fn submit(&self, job: CheckJob) -> Checked {
        let source = &job.source;
        let kind = source.kind;
        let shader = ValidatedSpirv::new(
            Arc::clone(&source.words),
            kind.vertex(),
            kind.allowance(),
            kind.window_image(),
        )
        .expect("a committed shader within the bounds");
        let output_sha256 =
            Sha256::digest(crate::app::shaders::child::words_bytes(&source.words)).into();
        self.0.deliver(CheckResult {
            ticket: job.ticket,
            outcome: Outcome::Ready(CheckedShader {
                shader,
                output_sha256,
            }),
        });
        Checked::Queued
    }

    fn forget_before(&self, _: u64) {}
}

/// The tests' pipeline helper in the test's process: each blob compiled cold on a device of
/// the test's own (as kokeWM's helper process opens one), on a thread, and kept by its key
/// as the helper's store keeps it; a job that is not fresh gets the kept blob. While `held`,
/// the jobs wait for [`Helper::release`].
pub(super) struct Helper {
    builder: PipelineBuilder,
    inbox: Mutex<Option<Arc<MadeInbox>>>,
    held: AtomicBool,
    waiting: Mutex<Vec<MakeJob>>,
    kept: Mutex<HashMap<UserPipelineKey, Arc<[u8]>>>,
    compiled: AtomicUsize,
}

impl Helper {
    pub(super) fn new(builder: PipelineBuilder) -> Arc<Self> {
        Arc::new(Self {
            builder,
            inbox: Mutex::new(None),
            held: AtomicBool::new(false),
            waiting: Mutex::new(Vec::new()),
            kept: Mutex::new(HashMap::new()),
            compiled: AtomicUsize::new(0),
        })
    }

    /// The pipelines of the declared shaders, their blobs made by this helper.
    pub(super) fn pipelines(self: &Arc<Self>) -> ShaderPipelines {
        let helper = Arc::clone(self);
        ShaderPipelines::new(Box::new(move |_, _, inbox| {
            *helper.inbox.lock().unwrap() = Some(inbox);
            Box::new(Queue(Arc::clone(&helper)))
        }))
    }

    fn make(&self, job: MakeJob) {
        let kept = if job.fresh {
            None
        } else {
            self.kept.lock().unwrap().get(&job.key).cloned()
        };
        let blob = kept.unwrap_or_else(|| {
            let kind = job.kind;
            let shader = ValidatedSpirv::new(
                Arc::clone(&job.words),
                kind.vertex(),
                kind.allowance(),
                kind.window_image(),
            )
            .expect("checked words");
            let desc = job.key.desc(&shader);
            let builder = &self.builder;
            let blob: Arc<[u8]> = std::thread::scope(|s| s.spawn(|| builder.compile(&desc)).join())
                .expect("the compiling thread")
                .expect("a cold compile")
                .into();
            self.kept.lock().unwrap().insert(job.key, Arc::clone(&blob));
            self.compiled.fetch_add(1, Ordering::SeqCst);
            blob
        });
        let inbox = self.inbox.lock().unwrap().clone().expect("started");
        inbox.deliver(job.key, Made::Blob(blob));
    }

    fn hold(&self) {
        self.held.store(true, Ordering::SeqCst);
    }

    /// Makes the jobs that waited, and those to come at once.
    fn release(&self) {
        self.held.store(false, Ordering::SeqCst);
        let waiting = std::mem::take(&mut *self.waiting.lock().unwrap());
        for job in waiting {
            self.make(job);
        }
    }
}

struct Queue(Arc<Helper>);

impl BlobMaker for Queue {
    fn submit(&self, job: MakeJob) -> Submitted {
        if self.0.held.load(Ordering::SeqCst) {
            self.0.waiting.lock().unwrap().push(job);
        } else {
            self.0.make(job);
        }
        Submitted::Queued
    }
}

/// A point of a build where the renderer's pipeline worker stops, once armed, for one build,
/// until the test lets it go on (at most 10 s, so that a failed test does not hold the worker).
#[derive(Default)]
struct Pause {
    armed: AtomicBool,
    entered: AtomicBool,
    go: Mutex<bool>,
    went: Condvar,
}

impl Pause {
    fn hook(self: &Arc<Self>) -> Arc<dyn Fn() + Send + Sync> {
        let pause = Arc::clone(self);
        Arc::new(move || {
            if pause.armed.swap(false, Ordering::SeqCst) {
                pause.entered.store(true, Ordering::SeqCst);
                let go = pause.go.lock().unwrap();
                let (mut go, _) = pause
                    .went
                    .wait_timeout_while(go, Duration::from_secs(10), |go| !*go)
                    .unwrap();
                *go = false;
            }
        })
    }

    fn arm(&self) {
        self.entered.store(false, Ordering::SeqCst);
        *self.go.lock().unwrap() = false;
        self.armed.store(true, Ordering::SeqCst);
    }

    fn entered(&self) -> bool {
        self.entered.load(Ordering::SeqCst)
    }

    fn go_on(&self) {
        *self.go.lock().unwrap() = true;
        self.went.notify_all();
    }

    /// Lets the worker go on, from a thread of its own, once `census` counts two devices (the
    /// rebuild made the new one; the main thread destroys the lost one next, which waits for
    /// the build the worker holds) and `after` more; returns whether it saw the two (it lets
    /// the worker go on after about 5 s regardless, so that a failed test does not hold it).
    fn go_on_in_the_drain(
        self: &Arc<Self>,
        census: Census,
        after: Duration,
    ) -> std::thread::JoinHandle<bool> {
        let pause = Arc::clone(self);
        std::thread::spawn(move || {
            let mut both = false;
            for _ in 0..5_000 {
                both = census.snapshot().count(DEVICES) >= 2;
                if both {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(after);
            pause.go_on();
            both
        })
    }
}

/// The four points of a build a loss comes at (G4; CX2-5).
#[derive(Copy, Clone, Debug)]
enum BuildPoint {
    /// After the build started, before it calls Vulkan (`hook_builds`).
    Started,
    /// Built, before the worker sends its completion notice.
    BeforeNotice,
    /// The main thread waits for the notice: the generation goes while the worker holds it.
    WhileWaiting,
    /// The notice was sent; the main thread has not adopted the pipeline.
    BeforeAdoption,
}

/// The users' shaders of the test, its helper, the pauses of the current generation and the
/// windows.
struct Rig {
    helper: Arc<Helper>,
    in_build: Arc<Pause>,
    after_build: Arc<Pause>,
    /// The worker's sent results (`set_after_send`), of every generation.
    sent_tx: Sender<u64>,
    sent: Receiver<u64>,
    solid: DeclareShader,
    fill: DeclareShader,
    backdrop: DeclareShader,
    /// The window the effect draws (the other window's decoration's fills draw throughout).
    effected: WindowId,
}

impl Rig {
    fn keys(&self) -> [ShaderKey; 3] {
        [
            key_of(&self.solid),
            key_of(&self.fill),
            key_of(&self.backdrop),
        ]
    }

    /// The pauses go on the current generation: its device's builds and its table's worker
    /// (which starts at the generation's first request, which the helper's hold puts after
    /// this).
    fn install(&self, s: &mut Session) {
        let vk = s.app.runtime.renderer_mut();
        hook_builds(&vk.gpu().pipeline_builder(), self.in_build.hook());
        vk.user_pipelines_mut()
            .set_after_build(self.after_build.hook());
        let sent = self.sent_tx.clone();
        vk.user_pipelines_mut().set_after_send(Arc::new(move |id| {
            let _ = sent.send(id);
        }));
    }

    /// The policy's declarations: the decoration whose nodes the UI fills fill, and the effect
    /// that names `SOLID` (`on`) or not.
    fn declare(&self, s: &mut Session, on: bool) {
        let mut batch = vec![
            Command::ResetDeclarations,
            filled_decoration(
                &[
                    (3, &self.fill.key, vec![0.0, 0.5, 1.0, 1.0]),
                    (5, &self.backdrop.key, Vec::new()),
                ],
                None,
            ),
        ];
        if on {
            batch.push(Command::DeclareEffect(Box::new(effect_naming(
                &self.solid.key,
            ))));
        }
        s.app.runtime.state_mut().apply_commands(batch, 4);
    }

    /// The effect's window minimizes, drawn by the effect for 5 s; returns once fx runs it.
    fn start_effect(&self, s: &mut Session, client: &mut TestClient) {
        let id = self.effected;
        let shown = s.app.runtime.state().windows.shown_at(id).is_some();
        assert!(shown, "the effect's window shows");
        s.app.runtime.state_mut().apply_batch(vec![
            Effect::Transition(
                TransitionTarget::Minimize(id),
                TransitionChoice::UserEffect {
                    effect: EFFECT,
                    otherwise: Box::new(TransitionChoice::AtOnce),
                    timing: Some(RuleTiming {
                        duration: LONG,
                        curve: AnimationCurve::Linear,
                    }),
                },
            ),
            Effect::Wm(WmOp::SetMinimized(id, true)),
        ]);
        for _ in 0..super::MAX_ITERATIONS {
            if s.app.runtime.state().fx().declared_transitions() == 1 {
                return;
            }
            s.iterate(Some(client));
        }
        let state = s.app.runtime.state();
        panic!(
            "fx does not run the effect on the minimize: shown {:?}, fx's effects {:?} (revision \
             {:?}), runs it {}, under way {:?}",
            state.windows.shown_at(id),
            state.fx().declared_ids(),
            state.fx().declared_revision(EFFECT),
            state
                .fx()
                .runs_declared(EFFECT, crate::fx::declared::Kind::Minimize),
            state.fx_under_way(),
        );
    }

    /// The effect's window is restored at once (its effect ends).
    fn end_effect(&self, s: &mut Session) {
        let id = self.effected;
        s.app.runtime.state_mut().apply_batch(vec![
            Effect::Transition(TransitionTarget::Minimize(id), TransitionChoice::AtOnce),
            Effect::Wm(WmOp::SetMinimized(id, false)),
        ]);
    }

    /// How many submissions drew each of the shaders.
    fn drawn(&self, s: &Session) -> [u64; 3] {
        let uses = &s.app.runtime.state().effect_uses;
        self.keys().map(|key| uses.times_drawn(&key.0))
    }

    /// Iterates until each shader is drawn by a submission after `since` was counted.
    fn until_drawn(&self, s: &mut Session, client: &mut TestClient, since: [u64; 3], what: &str) {
        for _ in 0..super::MAX_ITERATIONS {
            s.iterate(Some(client));
            if self
                .drawn(s)
                .iter()
                .zip(since)
                .all(|(now, then)| *now > then)
            {
                return;
            }
        }
        let fills = count(s, crate::app::ui::paint::fills::UI_FILL_TEXTURES);
        let state = s.app.runtime.state();
        let named = |key: [u8; 32]| {
            let keys = self.keys();
            ["solid", "fill", "backdrop"][keys.iter().position(|k| k.0 == key).unwrap_or(0)]
        };
        let rows: Vec<String> = (state.shader_rows().iter())
            .map(|r| {
                format!(
                    "{} {:?} {:?} {:?}",
                    named(r.key),
                    r.status,
                    r.trial,
                    r.pipeline
                )
            })
            .collect();
        let fill_shaders: Vec<&str> = (state.ui_paint.fill_shaders().into_iter())
            .map(named)
            .collect();
        panic!(
            "{what}: drawn {:?} since {since:?} (solid, fill, backdrop); rows {rows:?}; fx's \
             effects {:?}, declared transitions {}; fill caches {fills}, of {fill_shaders:?}",
            self.drawn(s),
            state.fx().declared_ids(),
            state.fx().declared_transitions(),
        );
    }

    /// Whether every shader's trial is proven, and no heavy path is on trial (the effect draws
    /// with none: ADR-027 decision 13's heavy effects).
    fn proven(&self, s: &Session) -> bool {
        let state = s.app.runtime.state();
        let rows = state.shader_rows();
        rows.len() == 3
            && rows.iter().all(|row| row.trial == TrialState::Proven)
            && (state.effects().status().iter()).all(|e| e.trial != TrialState::Trying)
    }

    /// Every shader is ready, none refused or quarantined, each proven.
    fn none_refused(&self, s: &Session, n: usize) {
        let state = s.app.runtime.state();
        let keys = self.keys();
        let rows: Vec<(&str, ShaderStatus, TrialState)> = (state.shader_rows().into_iter())
            .map(|row| {
                let at = keys
                    .iter()
                    .position(|k| k.0 == row.key)
                    .expect("a key of the test");
                (["solid", "fill", "backdrop"][at], row.status, row.trial)
            })
            .collect();
        assert_eq!(rows.len(), 3, "loss {n}: {rows:?}");
        for (_, status, trial) in &rows {
            assert_eq!(*status, ShaderStatus::Ready, "loss {n}: {rows:?}");
            assert_eq!(*trial, TrialState::Proven, "loss {n}: {rows:?}");
        }
        let quarantined: Vec<_> = (state.effects().status().into_iter())
            .filter(|e| e.trial == TrialState::Quarantined)
            .map(|e| e.effect)
            .collect();
        assert!(quarantined.is_empty(), "loss {n}: {quarantined:?}");
    }
}

/// The SDK's fade sample (the wire fixture `effects-sdk`'s effect 2: the window as it is, its
/// alpha; no snapshot input, no squeeze output, so it draws with no heavy path) running on a
/// minimize too, drawn with the shader of `key`, no fallback.
fn effect_naming(key: &[u8]) -> DeclareEffect {
    use koke_policy::contract::{EffectKind, FromPolicy};
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proto/kokewm/policy/v1/testdata/tier4/effects-sdk.frames"
    );
    let mut decoder = koke_policy::wire::Decoder::default();
    decoder.push(&std::fs::read(fixture).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    let Some(Command::DeclareEffect(declare)) = commands.into_iter().nth(1) else {
        unreachable!("the SDK's fade");
    };
    let mut declare = *declare;
    assert_eq!(declare.id.0, EFFECT);
    let body = declare.body.as_mut().expect("a body");
    body.kinds.push(EffectKind::Minimize);
    body.fallback = None;
    body.shader = Some(EffectShader {
        key: key.to_vec(),
        params: Vec::new(),
        second: None,
    });
    declare
}

/// The app id of the window the policy's decoration of shader-filled nodes is for.
pub(super) const FILLED: &str = "org.kokewm.test.filled";

/// The policy's decoration (as a host declares it: `UiDeclare` of slot 1) of the windows of
/// [`FILLED`]: a bar of `BAR` px of `nodes` side by side, each filled by its shader with its
/// params, over the client area; the whole of it filled with `under` (under the bar and the
/// client), if given.
pub(super) fn filled_decoration(
    nodes: &[(u32, &[u8], Vec<f32>)],
    under: Option<UiFill>,
) -> Command {
    let filled = |(id, key, params): &(u32, &[u8], Vec<f32>)| UiNode {
        style: Some(UiStyle {
            grow: Some(1.0),
            fill: Some(UiFill::Shader(UiShaderFill {
                key: key.to_vec(),
                params: params.clone(),
                animated: false,
            })),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(*id))
    };
    let bar = UiNode {
        children: nodes.iter().map(filled).collect(),
        style: Some(UiStyle {
            height: Some(UiLength::Px(BAR as f32)),
            direction: Some(UiDirection::Row),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(2))
    };
    let client = UiNode {
        content: UiContent::ClientArea,
        ..UiNode::new(UiNodeId(4))
    };
    let decoration = UiDecoration {
        window_match: Some(WindowMatch {
            app_id: FILLED.into(),
            roles: Vec::new(),
        }),
        insets: Some(UiInsets {
            top: BAR as u32,
            right: 0,
            bottom: 0,
            left: 0,
        }),
        root: UiNode {
            children: vec![bar, client],
            style: Some(UiStyle {
                direction: Some(UiDirection::Column),
                fill: under,
                ..UiStyle::default()
            }),
            ..UiNode::new(UiNodeId(1))
        },
        space: None,
        insets_cases: Vec::new(),
        default_package: false,
        rebuild_on: None,
    };
    Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(decoration)),
        revision: 1,
    }))
}

/// Maps a white window of [`FILLED`] in a server-side decoration (the policy's, by its
/// app id). Its buffer commit is applied first: the outputs may have settled before it is
/// even read.
pub(super) fn map_decorated(s: &mut Session, client: &mut TestClient) -> WindowId {
    let before = window_ids(s);
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_app_id(toplevel, FILLED).expect("its app id");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let (width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    let applied = client.sync();
    s.until(client, "the buffer commit is applied", |_, c| {
        c.is_synced(applied)
    });
    s.until(client, "the outputs settle", |s, _| s.settled());
    *window_ids(s)
        .iter()
        .find(|id| !before.contains(id))
        .expect("the new window")
}

/// Loss `n`: injected, the device rebuilt (one device left), the pauses put on the new
/// generation before its first request (the helper held meanwhile); then the shaders draw
/// again in it, from the kept blobs.
fn lose(
    rig: &Rig,
    s: &mut Session,
    client: &mut TestClient,
    n: usize,
    at: Option<BuildPoint>,
) -> [u64; 3] {
    let rebuilds = s.app.recovery.rebuilds();
    rig.helper.hold();
    let release = match at {
        None | Some(BuildPoint::Started) | Some(BuildPoint::BeforeNotice) => {
            let pause = if matches!(at, Some(BuildPoint::Started)) {
                &rig.in_build
            } else {
                &rig.after_build
            };
            s.app.inject_gpu_lost();
            if at.is_some() {
                // The worker goes on with the device lost: its result, built or not, goes back
                // to the table as lost (or to the device, once the table is gone).
                pause.go_on();
                std::thread::sleep(Duration::from_millis(50));
            }
            None
        }
        Some(BuildPoint::WhileWaiting) => {
            // The main thread has polled and found nothing; the loss comes, and the worker is
            // let go only once the main thread destroys the lost device, which waits for the
            // build the worker holds (the rebuild makes the new device first: a release on a
            // timer from the loss came before that destruction, and nothing waited).
            s.iterate(Some(client));
            let census = s.app.runtime.state().census().clone();
            s.app.inject_gpu_lost();
            Some(
                rig.after_build
                    .go_on_in_the_drain(census, Duration::from_millis(500)),
            )
        }
        Some(BuildPoint::BeforeAdoption) => {
            // The worker is stopped: nothing it sent before is the stopped build's notice.
            while rig.sent.try_recv().is_ok() {}
            rig.after_build.go_on();
            assert!(
                rig.sent.recv_timeout(Duration::from_secs(10)).is_ok(),
                "loss {n}: the worker sent its notice"
            );
            s.app.inject_gpu_lost();
            None
        }
    };
    s.until(client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() > rebuilds || s.app.stop.is_stopping()
    });
    assert!(
        !s.app.stop.is_stopping(),
        "loss {n}: {:?}",
        s.app.stop.reason()
    );
    if let Some(release) = release {
        let in_the_drain = release.join().expect("the releasing thread");
        assert!(
            in_the_drain,
            "loss {n}: the worker was let go while the lost device was being destroyed"
        );
    }
    // No pipeline of the new generation is asked for before the pauses are on it (the
    // helper is held), so none of its frames drew a user's shader yet.
    let rebuilt = rig.drawn(s);
    rig.install(s);
    rig.helper.release();
    s.until(client, "a frame of the new device flips", |s, _| {
        s.app.recovery.deadline().is_none()
    });
    assert_eq!(count(s, DEVICES), 1, "loss {n}: one device");
    // Until they land, an effect that names a shader draws its fallback (none here: at once).
    iterate_until(
        s,
        client,
        "every pipeline is built in the new generation",
        |s| {
            let rows = s.app.runtime.state().shader_rows();
            rows.iter()
                .all(|row| row.pipeline == Some(crate::app::ipc::shaders::Pipeline::Built))
        },
    );
    rebuilt
}

/// A build in the current generation stopped at `point`: the effect's shader is forgotten
/// (its pipeline leaves the table) and named again, which asks the table for it again; the
/// worker stops at the point.
fn build_stopped_at(rig: &Rig, s: &mut Session, client: &mut TestClient, point: BuildPoint) {
    let solid = key_of(&rig.solid);
    let pipeline = |s: &Session| {
        let rows = s.app.runtime.state().shader_rows();
        rows.into_iter()
            .find(|row| ShaderKey(row.key) == solid)
            .and_then(|row| row.pipeline)
    };
    rig.declare(s, false);
    iterate_until(s, client, "the effect's pipeline leaves the table", |s| {
        !matches!(pipeline(s), Some(crate::app::ipc::shaders::Pipeline::Built))
    });
    match point {
        BuildPoint::Started => rig.in_build.arm(),
        _ => rig.after_build.arm(),
    }
    rig.declare(s, true);
    let pause = match point {
        BuildPoint::Started => &rig.in_build,
        _ => &rig.after_build,
    };
    iterate_until(s, client, "the worker stops at the point", |_| {
        pause.entered()
    });
}

/// F's L3 (m7-plan 4.10; G4, G6): see the module documentation.
#[test]
fn ten_losses_with_users_shaders_drawing() {
    let env = GpuTestEnv::new("ten_losses_with_users_shaders_drawing");
    let helper_device = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: Census::default(),
        validation: Validation::Off,
        max_in_flight: NonZeroU32::MIN,
        epoch: DeviceEpoch::FIRST,
        timeline_from: GpuPoint::ZERO,
    })
    .expect("the helper's device");
    let trial_dir = tempfile::tempdir().expect("a trial directory");
    let (mut s, mut client) = session(&env);
    let (sent_tx, sent) = mpsc::channel();
    let rig = Rig {
        helper: Helper::new(helper_device.pipeline_builder()),
        in_build: Arc::default(),
        after_build: Arc::default(),
        sent_tx,
        sent,
        solid: declaration(WireKind::WindowPlane, SOLID),
        fill: declaration(WireKind::UiFill, FILL),
        backdrop: declaration(WireKind::UiFill, BACKDROP),
        effected: WindowId::from_parts(0, 0),
    };
    rig.install(&mut s);
    let state = s.app.runtime.state_mut();
    // The declared effect's CPU watch, which is not what this test looks at, never stops it in
    // a debug build on a GPU that other tests share.
    state.fx_mut().set_cpu_meter(std::rc::Rc::new(Untimed));
    state.start_effects(Trials::open(TrialPlace {
        state: Some(trial_dir.path()),
        bypass: false,
        build: BuildId::of(BUILD, || Err(std::io::ErrorKind::NotFound.into())),
    }));
    state.set_policy_shaders(DeclaredShaders::new(Box::new(|inbox| {
        Box::new(Checks(inbox))
    })));
    state.set_policy_pipelines(rig.helper.pipelines());
    for declared in [&rig.solid, &rig.fill, &rig.backdrop] {
        state.declare_policy_shader(declared.clone());
    }
    rig.declare(&mut s, true);
    let decorated = map_decorated(&mut s, &mut client);
    s.map_white_window(&mut client);
    let effected = *window_ids(&s)
        .iter()
        .find(|&&id| id != decorated)
        .expect("the effect's window");
    let rig = Rig { effected, ..rig };
    // Apart, so that both draw whole.
    s.app
        .runtime
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(
            effected,
            koke_geom::Rect::new(
                Point::new(160.0, 100.0),
                koke_geom::Size::new(f64::from(WINDOW.0), f64::from(WINDOW.1)).expect("a size"),
            )
            .expect("a rect"),
        )));

    // The warm-up: everything drawn once, then proven on the session's own clock (its trials'
    // 10 s without a loss, as its idle maintenance sees them), the census at rest the baseline.
    // A11: the effect starts with its shader once its pipeline is built (before, it would start
    // at once: it declares no fallback).
    iterate_until(&mut s, &mut client, "every pipeline is built", |s| {
        all_built(s)
    });
    rig.start_effect(&mut s, &mut client);
    rig.until_drawn(&mut s, &mut client, [0; 3], "every shader draws");
    rig.end_effect(&mut s);
    let clock = MonotonicClock;
    let deadline = (clock.now())
        .checked_add(crate::app::trial::PROVEN_AFTER * 2)
        .expect("a time");
    while !rig.proven(&s) {
        assert!(
            clock.now() < deadline,
            "the trials are not proven within twice their time"
        );
        s.iterate(Some(&mut client));
    }
    rig.none_refused(&s, 0);
    let compiled = rig.helper.compiled.load(Ordering::SeqCst);
    assert_eq!(compiled, 3, "a blob for each pipeline");
    let ledger = Ledger::new(still_census(&mut s, &mut client));

    let points = [
        BuildPoint::Started,
        BuildPoint::BeforeNotice,
        BuildPoint::WhileWaiting,
        BuildPoint::BeforeAdoption,
    ];
    for n in 1..=LOSSES {
        let at = points.get(n - 1).copied();
        match at {
            Some(point) => build_stopped_at(&rig, &mut s, &mut client, point),
            None => {
                let before = rig.drawn(&s);
                rig.start_effect(&mut s, &mut client);
                iterate_until(&mut s, &mut client, "the effect draws", |s| {
                    rig.drawn(s)[0] > before[0]
                });
            }
        }
        let rebuilt = lose(&rig, &mut s, &mut client, n, at);
        rig.end_effect(&mut s);
        rig.start_effect(&mut s, &mut client);
        rig.until_drawn(
            &mut s,
            &mut client,
            rebuilt,
            &format!("loss {n}: every shader draws again in the new generation"),
        );
        rig.end_effect(&mut s);
        rig.none_refused(&s, n);
        assert_eq!(
            rig.helper.compiled.load(Ordering::SeqCst),
            compiled,
            "loss {n}: asked again from the kept blobs, nothing compiled"
        );
        expect_back(&mut s, &mut client, &ledger, n);
    }
    drop(client);
    s.end();
    drop(helper_device);
    env.finish();
}

/// Losses in the middle of a close a policy's own effect bends and its `WindowMesh` shader draws
/// (the user's decision of 2026-12-26), with the mask of the window's glass, in an image the
/// output's scene keeps from frame to frame: each ends the ghost, and that image with the lost
/// device's scene; the next close blurs its glass by the shader on the new device, from the kept
/// blob.
#[test]
fn losses_in_the_middle_of_a_close_a_users_mesh_shader_draws() {
    let env = GpuTestEnv::new("losses_in_the_middle_of_a_close_a_users_mesh_shader_draws");
    let helper_device = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: Census::default(),
        validation: Validation::Off,
        max_in_flight: NonZeroU32::MIN,
        epoch: DeviceEpoch::FIRST,
        timeline_from: GpuPoint::ZERO,
    })
    .expect("the helper's device");
    let helper = Helper::new(helper_device.pipeline_builder());
    let (mut s, client) = session(&env);
    let cut = declaration(WireKind::WindowMesh, CUT);
    let state = s.app.runtime.state_mut();
    state.set_policy_shaders(DeclaredShaders::new(Box::new(|inbox| {
        Box::new(Checks(inbox))
    })));
    state.set_policy_pipelines(helper.pipelines());
    state.declare_policy_shader(cut.clone());
    // It keeps the window whole, a little translucent.
    let shader = EffectShader {
        key: cut.key.clone(),
        params: vec![1.0, 0.8, 0.0, 0.0],
        second: None,
    };
    crate::app::windows::closing::testing::close_bent_drawn_by(state, shader);
    let mut ghost = BentGhost {
        shader: Some(key_of(&cut)),
    };
    losses(env, s, client, &mut ghost, 3);
    drop(helper_device);
}

/// The common budget's sibling of the ten losses (m7-plan 4.7's 共通の予算, CX2-11; G6): a
/// decoration of ten shader-filled nodes, more than one output frame's user draws (8), whose
/// caches all go with the device, and two small windows a declared effect draws with `SOLID`
/// through each loss (J-7627: the scout plan's two effect windows; the queued fills come first
/// in a frame's budget, the effects' draws last). In the new generation the fills' textures are
/// made at their first frame and their redraws queued, and the frames that follow draw them
/// within the budget, spread over at least two submissions, the effects drawing again too,
/// until none waits (the outputs settle once the effects end: a redraw that waits asks for
/// frames; CXR1-2: no redraw is left queued then) and the census is back to its baseline.
/// After each loss the ten nodes' params change at once (a content change of the caches kept:
/// their redraws are queued on their textures, more than a frame's budget), and the frames
/// they ask for alone draw them all (CXR1-1).
#[test]
fn a_loss_with_more_fills_than_the_budget_spreads_their_redraws() {
    let env = GpuTestEnv::new("a_loss_with_more_fills_than_the_budget_spreads_their_redraws");
    let restarted = losses_with_more_fills_than_the_budget(env, Duration::ZERO);
    eprintln!("{restarted} of 3 rebuilds came after the simulation jumped");
}

/// The same when each rebuild comes later than the simulation's longest step after the last
/// frame (`MAX_SIM_ADVANCE`; a loaded machine's rebuild, as a stall of the loop before each
/// loss): the effects are at their end then (ADR-006 decision 5), and draw on the new device
/// once they start again.
#[test]
fn a_loss_with_more_fills_than_the_budget_whose_rebuild_outlasts_the_simulations_step() {
    let env = GpuTestEnv::new(
        "a_loss_with_more_fills_than_the_budget_whose_rebuild_outlasts_the_simulations_step",
    );
    let stall = MAX_SIM_ADVANCE + Duration::from_millis(100);
    let restarted = losses_with_more_fills_than_the_budget(env, stall);
    assert_eq!(restarted, 3, "each rebuild came after a jump");
}

/// Three losses as [`a_loss_with_more_fills_than_the_budget_spreads_their_redraws`] says, the
/// loop stalled for `stall` before each. Returns after how many of them the effects started
/// again, since the simulation had jumped to their end.
fn losses_with_more_fills_than_the_budget(env: GpuTestEnv, stall: Duration) -> usize {
    const NODES: u32 = 10;
    /// How often the effects start at most until they draw a frame before a jump.
    const STARTS: usize = 10;
    /// How much more than the time between two frames, as a test sees it, there may be between
    /// their targets, which the simulation goes by.
    const AHEAD: Duration = Duration::from_millis(100);
    let helper_device = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: Census::default(),
        validation: Validation::Off,
        max_in_flight: NonZeroU32::MIN,
        epoch: DeviceEpoch::FIRST,
        timeline_from: GpuPoint::ZERO,
    })
    .expect("the helper's device");
    let helper = Helper::new(helper_device.pipeline_builder());
    let (mut s, mut client) = session(&env);
    let fill = declaration(WireKind::UiFill, FILL);
    let solid = declaration(WireKind::WindowPlane, SOLID);
    let state = s.app.runtime.state_mut();
    // The declared effect's CPU watch never stops it in a debug build on a shared GPU.
    state.fx_mut().set_cpu_meter(std::rc::Rc::new(Untimed));
    state.set_policy_shaders(DeclaredShaders::new(Box::new(|inbox| {
        Box::new(Checks(inbox))
    })));
    state.set_policy_pipelines(helper.pipelines());
    state.declare_policy_shader(fill.clone());
    state.declare_policy_shader(solid.clone());
    let nodes: Vec<(u32, &[u8], Vec<f32>)> = (0..NODES)
        .map(|n| (10 + n, fill.key.as_slice(), vec![0.0, 0.5, 1.0, 1.0]))
        .collect();
    s.app.runtime.state_mut().apply_commands(
        vec![
            Command::ResetDeclarations,
            filled_decoration(&nodes, None),
            Command::DeclareEffect(Box::new(effect_naming(&solid.key))),
        ],
        4,
    );
    let decorated = map_decorated(&mut s, &mut client);
    s.map_white_window(&mut client);
    s.map_white_window(&mut client);
    let effected: Vec<WindowId> = (window_ids(&s).into_iter())
        .filter(|&id| id != decorated)
        .collect();
    assert_eq!(
        effected.len(),
        2,
        "two windows for the effect: {effected:?}"
    );
    // Apart, below the decorated window, so that each draws whole.
    for (n, &id) in effected.iter().enumerate() {
        let x = 20.0 + 150.0 * n as f64;
        let rect = koke_geom::Rect::new(
            Point::new(x, 150.0),
            koke_geom::Size::new(f64::from(WINDOW.0), f64::from(WINDOW.1)).expect("a size"),
        )
        .expect("a rect");
        (s.app.runtime.state_mut()).apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    }
    let minimize = |s: &mut Session, on: bool| {
        let mut batch = Vec::new();
        for &id in &effected {
            let choice = if on {
                TransitionChoice::UserEffect {
                    effect: EFFECT,
                    otherwise: Box::new(TransitionChoice::AtOnce),
                    timing: Some(RuleTiming {
                        duration: LONG,
                        curve: AnimationCurve::Linear,
                    }),
                }
            } else {
                TransitionChoice::AtOnce
            };
            batch.push(Effect::Transition(TransitionTarget::Minimize(id), choice));
            batch.push(Effect::Wm(WmOp::SetMinimized(id, on)));
        }
        let state = s.app.runtime.state_mut();
        state.apply_batch(batch);
        if on {
            let under_way = state.fx().declared_transitions();
            assert_eq!(under_way, 2, "fx runs the effect on both windows");
        }
    };
    let drawn = |s: &Session, key: &DeclareShader| {
        (s.app.runtime.state().effect_uses).times_drawn(&key_of(key).0)
    };
    let jumps = |s: &mut Session| s.app.runtime.state_mut().fx_mut().sim_jumps();
    // The effects draw a frame more than `than`, and whether they started again for it: they
    // do if the simulation jumped, which had made `seen` jumps at `since`; never because of a
    // loss, nor of a gap that the simulation steps over.
    let effect_draws = |s: &mut Session,
                        client: &mut TestClient,
                        than: u64,
                        (mut seen, mut since): (u64, MonoTime)| {
        for start in 0..STARTS {
            iterate_until(s, client, "the effect draws, or is at its end", |s| {
                drawn(s, &solid) > than || s.app.runtime.state().fx().declared_transitions() == 0
            });
            if drawn(s, &solid) > than {
                return start > 0;
            }
            let gap = MonotonicClock.now().checked_duration_since(since);
            let (now, gap) = (jumps(s), gap.expect("the clock goes on"));
            assert!(now > seen, "a loss does not end the effect: {now} jumps");
            assert!(gap + AHEAD > MAX_SIM_ADVANCE, "a jump over {gap:?} at most");
            minimize(s, false);
            // Before its pipeline is built on the new device, the effect gives way to its
            // choice's other.
            iterate_until(s, client, "every pipeline is built again", |s| all_built(s));
            (seen, since) = (jumps(s), MonotonicClock.now());
            minimize(s, true);
        }
        panic!("in {STARTS} starts the simulation jumped before each frame of the effect");
    };
    let fills = |s: &mut Session| count(s, crate::app::ui::paint::fills::UI_FILL_TEXTURES);
    let pending = |s: &Session| s.app.runtime.pending_ui_fills();
    let restyle = |s: &mut Session, revision: u32, alpha: f32| {
        let nodes: Vec<(u32, &[u8], Vec<f32>)> = (0..NODES)
            .map(|n| (10 + n, fill.key.as_slice(), vec![0.0, 0.5, 1.0, alpha]))
            .collect();
        let Command::UiDeclare(mut declare) = filled_decoration(&nodes, None) else {
            unreachable!("a UI declaration");
        };
        declare.revision = revision;
        (s.app.runtime.state_mut()).apply_commands(vec![Command::UiDeclare(declare)], 4);
    };
    iterate_until(&mut s, &mut client, "the fills are drawn", |s| {
        fills(s) == u64::from(NODES) && drawn(s, &fill) >= 2
    });
    // A11: the effect starts with its shader once its pipeline is built.
    iterate_until(&mut s, &mut client, "every pipeline is built", |s| {
        all_built(s)
    });
    let mut started = (jumps(&mut s), MonotonicClock.now());
    minimize(&mut s, true);
    effect_draws(&mut s, &mut client, 0, started);
    minimize(&mut s, false);
    let ledger = Ledger::new(still_census(&mut s, &mut client));
    let mut restarted = 0;
    for n in 1..=3 {
        started = (jumps(&mut s), MonotonicClock.now());
        minimize(&mut s, true);
        let before_effect = drawn(&s, &solid);
        effect_draws(&mut s, &mut client, before_effect, started);
        started = (jumps(&mut s), MonotonicClock.now());
        std::thread::sleep(stall);
        let before = drawn(&s, &fill);
        let rebuilds = s.app.recovery.rebuilds();
        s.app.inject_gpu_lost();
        s.until(&mut client, "the device is rebuilt", |s, _| {
            s.app.recovery.rebuilds() > rebuilds || s.app.stop.is_stopping()
        });
        assert!(
            !s.app.stop.is_stopping(),
            "loss {n}: {:?}",
            s.app.stop.reason()
        );
        let rebuilt = drawn(&s, &solid);
        s.until(&mut client, "a frame of the new device flips", |s, _| {
            s.app.recovery.deadline().is_none()
        });
        assert_eq!(count(&mut s, DEVICES), 1, "loss {n}: one device");
        // Again in the new generation.
        restarted += usize::from(effect_draws(&mut s, &mut client, rebuilt, started));
        minimize(&mut s, false);
        s.until(&mut client, "the outputs settle", |s, _| s.settled());
        let spread = drawn(&s, &fill) - before;
        assert!(
            spread >= 2,
            "loss {n}: {NODES} redraws within 8 a frame take two submissions or more: {spread}"
        );
        assert_eq!(fills(&mut s), u64::from(NODES), "loss {n}: a cache each");
        assert_eq!(pending(&s), 0, "loss {n}: no redraw left queued");

        let before = drawn(&s, &fill);
        let revision = 1 + u32::try_from(n).expect("a loss's number");
        restyle(&mut s, revision, 0.5 + 0.1 * revision as f32);
        iterate_until(
            &mut s,
            &mut client,
            &format!("loss {n}: the restyled fills draw"),
            |s| drawn(s, &fill) > before,
        );
        s.until(&mut client, "the restyled outputs settle", |s, _| {
            s.settled()
        });
        assert_eq!(
            pending(&s),
            0,
            "loss {n}: every restyled fill drew by the frames it asked for"
        );
        let spread = drawn(&s, &fill) - before;
        assert!(
            spread >= 2,
            "loss {n}: {NODES} restyled fills within 8 a frame take two submissions or more: \
             {spread}"
        );
        assert_eq!(fills(&mut s), u64::from(NODES), "loss {n}: no cache made");
        expect_back(&mut s, &mut client, &ledger, n);
    }
    assert_eq!(
        helper.compiled.load(Ordering::SeqCst),
        2,
        "a blob each, kept"
    );
    drop(client);
    s.end();
    drop(helper_device);
    env.finish();
    restarted
}

/// A window effect on a plane of ABI v1 (kokewm-core's shader test data) that draws the
/// window's image as it is, wherever the window lies.
const IDENTITY: &[u8] = include_bytes!("../../shaders/testdata/identity.frag.spv");
/// The declared state effect whose crossfade the user's shader draws (W9's E2).
const STATE_EFFECT: u32 = 7;

/// The policy's decoration (as a host declares it: `UiDeclare` of slot 1) of the windows of
/// [`FILLED`]: a bar of `BAR` px over the client area, the whole of it opaque red with corners
/// of 16, so that the client's lower corners are rounded by 16 about the same centres.
fn rounded_decoration() -> Command {
    let bar = UiNode {
        style: Some(UiStyle {
            height: Some(UiLength::Px(BAR as f32)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(2))
    };
    let client = UiNode {
        content: UiContent::ClientArea,
        ..UiNode::new(UiNodeId(4))
    };
    let decoration = UiDecoration {
        window_match: Some(WindowMatch {
            app_id: FILLED.into(),
            roles: Vec::new(),
        }),
        insets: Some(UiInsets {
            top: BAR as u32,
            right: 0,
            bottom: 0,
            left: 0,
        }),
        root: UiNode {
            children: vec![bar, client],
            style: Some(UiStyle {
                direction: Some(UiDirection::Column),
                corner_radius: Some(16.0),
                fill: Some(UiFill::Solid(0xFF00_00FF)),
                ..UiStyle::default()
            }),
            ..UiNode::new(UiNodeId(1))
        },
        space: None,
        insets_cases: Vec::new(),
        default_package: false,
        rebuild_on: None,
    };
    Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(decoration)),
        revision: 1,
    }))
}

/// The default package's crossfade (the wire fixture `effects-default`'s state effect: the
/// window's old contents crossfading into its new ones, of input OLD_AND_NEW) declared by the
/// policy as [`STATE_EFFECT`], drawn with the shader of `key` ([`IDENTITY`]), reading nothing
/// at binding 1.
fn identity_crossfade(key: &[u8]) -> DeclareEffect {
    let mut declare = crate::app::effects::declared::default_package::declarations()
        .into_iter()
        .find(|d| {
            d.body
                .as_ref()
                .is_some_and(|b| b.kinds == [koke_policy::contract::EffectKind::State])
        })
        .expect("the default package's state effect");
    declare.id = koke_policy::contract::EffectId(STATE_EFFECT);
    declare.default_package = false;
    declare.stands_for = None;
    let body = declare.body.as_mut().expect("a body");
    body.shader = Some(EffectShader {
        key: key.to_vec(),
        params: Vec::new(),
        second: None,
    });
    declare
}

/// UB4-2's rest (J-12056; W9's E2): a rounded decorated window's crossfade under a declared
/// state effect whose user's shader (the identity, which does not read the plane's radii)
/// draws it keeps the client's arc. A white window in the policy's decoration (opaque red,
/// corners of 16; the client's lower corners 16 about the same centres) rests on the session's
/// black desktop; the policy's command puts it in its place again with the declared crossfade
/// (5 s, linear). While the shader draws the crossfade, a pixel of the client's box outside its
/// lower-left arc (2.5 px in from the corner on each axis) is the desktop, as in the live frame
/// before, and the client's middle is white (the identity draws the new contents whole): were
/// the new contents the square client's layer, that pixel would be white too. The old contents
/// (their masked image) are not read by this shader: the CPU test
/// `app::windows::closing::decorated::tests::a_declared_crossfades_old_contents_are_drawn_through_the_clients_corners`
/// pins them.
#[test]
fn an_identity_users_shader_keeps_a_rounded_windows_crossfade_round() {
    let env = GpuTestEnv::new("an_identity_users_shader_keeps_a_rounded_windows_crossfade_round");
    let second = env.second_device();
    let helper_device = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: Census::default(),
        validation: Validation::Off,
        max_in_flight: NonZeroU32::MIN,
        epoch: DeviceEpoch::FIRST,
        timeline_from: GpuPoint::ZERO,
    })
    .expect("the helper's device");
    let helper = Helper::new(helper_device.pipeline_builder());
    let (mut s, mut client) = session(&env);
    let identity = declaration(WireKind::WindowPlane, IDENTITY);
    let state = s.app.runtime.state_mut();
    // The declared effect's CPU watch never stops it in a debug build on a shared GPU.
    state.fx_mut().set_cpu_meter(std::rc::Rc::new(Untimed));
    state.set_policy_shaders(DeclaredShaders::new(Box::new(|inbox| {
        Box::new(Checks(inbox))
    })));
    state.set_policy_pipelines(helper.pipelines());
    state.declare_policy_shader(identity.clone());
    s.app.runtime.state_mut().apply_commands(
        vec![
            Command::ResetDeclarations,
            rounded_decoration(),
            Command::DeclareEffect(Box::new(identity_crossfade(&identity.key))),
        ],
        4,
    );
    let id = map_decorated(&mut s, &mut client);
    let size = s
        .app
        .runtime
        .state()
        .windows()
        .rect(id)
        .expect("its frame")
        .size();
    let rect = koke_geom::Rect::new(Point::new(100.0, 60.0), size).expect("a rect");
    (s.app.runtime.state_mut()).apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    iterate_until(&mut s, &mut client, "every pipeline is built", |s| {
        all_built(s)
    });
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    assert_eq!(
        s.app.runtime.state().windows().rect(id),
        Some(rect),
        "the premise: the window rests where it was placed"
    );
    assert_eq!(
        (rect.width(), rect.height()),
        (f64::from(WINDOW.0), f64::from(WINDOW.1) + f64::from(BAR)),
        "the premise: the frame has the client's size and the bar's"
    );

    let corner = (rect.left() + 2.5, rect.bottom() - 2.5);
    let middle = (
        (rect.left() + rect.right()) / 2.0,
        rect.top() + f64::from(BAR) + f64::from(WINDOW.1) / 2.0,
    );
    let px =
        |image: &koke_render::reference::Image8, (x, y): (f64, f64)| image.rgba(x as u32, y as u32);
    let live = s.screen(0, &second);
    let desktop = live.rgba(4, 4);
    assert_eq!(
        desktop,
        [0, 0, 0, 255],
        "the premise: nothing but the desktop lies there"
    );
    assert_eq!(
        px(&live, corner),
        desktop,
        "the premise: the live frame cuts the client's corner"
    );
    assert_eq!(
        px(&live, middle)[..3],
        [255; 3],
        "the premise: a white client"
    );

    let drawn = |s: &Session| (s.app.runtime.state().effect_uses).times_drawn(&key_of(&identity).0);
    let before = drawn(&s);
    s.app.runtime.state_mut().apply_batch(vec![
        Effect::Transition(
            TransitionTarget::Resize(id),
            TransitionChoice::UserEffect {
                effect: STATE_EFFECT,
                otherwise: Box::new(TransitionChoice::AtOnce),
                timing: Some(RuleTiming {
                    duration: LONG,
                    curve: AnimationCurve::Linear,
                }),
            },
        ),
        Effect::Wm(WmOp::Place(id, rect)),
    ]);
    for _ in 0..super::MAX_ITERATIONS {
        if drawn(&s) >= before + 3 {
            break;
        }
        s.iterate(Some(&mut client));
    }
    let state = s.app.runtime.state();
    assert!(
        drawn(&s) >= before + 3,
        "the shader draws the crossfade: drawn {} since {before}; fx's effects {:?}, declared \
         transitions {}, under way {:?}",
        drawn(&s),
        state.fx().declared_ids(),
        state.fx().declared_transitions(),
        state.fx_under_way(),
    );
    let fading = s.screen(0, &second);
    let pixel = px(&fading, middle);
    assert_eq!(
        pixel[..3],
        [255; 3],
        "the identity draws the new contents whole: {pixel:?}"
    );
    let pixel = px(&fading, corner);
    let close = pixel[..3]
        .iter()
        .zip(&desktop[..3])
        .all(|(&p, &d)| p.abs_diff(d) <= 2);
    assert!(
        close,
        "the crossfade keeps the client's corner cut under the user's shader: {pixel:?}, the \
         desktop {desktop:?}"
    );

    s.app.runtime.state_mut().apply_batch(vec![
        Effect::Transition(TransitionTarget::Resize(id), TransitionChoice::AtOnce),
        Effect::Wm(WmOp::Place(id, rect)),
    ]);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    drop(client);
    s.end();
    drop(second);
    drop(helper_device);
    env.finish();
}

/// B5 through the product's exit (`HeadlessApp::exit`, `Runtime::exit`'s step 5): a session
/// whose zap is on trial and never used ends with `stop`; returns the trial state its next
/// start finds for zap. `lose_at_the_stop` loses the device after the stop was asked, before
/// the exit (the recovery records no loss then: the trials do not fail at the loss).
fn zap_after_an_end(env: &GpuTestEnv, stop: Stop, lose_at_the_stop: bool) -> TrialState {
    use crate::app::effects::Effect as Heavy;
    let trial_dir = tempfile::tempdir().expect("a trial directory");
    let place = || TrialPlace {
        state: Some(trial_dir.path()),
        bypass: false,
        build: BuildId::of(BUILD, || Err(std::io::ErrorKind::NotFound.into())),
    };
    let mut s = Session::start_with(
        env,
        "320x240@60",
        ValidationMode::Fatal,
        &["--debug-allow-gpu-lost"],
    );
    s.until_alone("the output settles", Session::settled);
    let now = s.app.runtime.now();
    let state = s.app.runtime.state_mut();
    state.start_effects(Trials::open(place()));
    assert!(
        state.effects_mut().admit(Heavy::Zap, now),
        "zap is on trial"
    );
    s.app.stop.stop(stop);
    if lose_at_the_stop {
        s.app.inject_gpu_lost();
    }
    let Session {
        mut event_loop,
        app,
        validation,
        ..
    } = s;
    let _ = app.exit(&mut event_loop, true, validation);
    Trials::<Heavy>::reopen(place).state_of(Heavy::Zap)
}

/// B5 (source A; ADR-027 decision 13's note of 2026-11-15) on the real GPU, through the
/// backend's exit: an orderly stop with the GPU done ends a trial no shown frame used (its
/// next start finds it untried); a stop for a failure (here the presents') keeps its marker,
/// as does an orderly stop whose exit finds the device lost (a loss after the stop, which the
/// recovery no longer records): the next start quarantines it.
#[test]
fn an_exit_ends_unshown_trials_only_when_orderly_with_the_gpu_done() {
    let env = GpuTestEnv::new("an_exit_ends_unshown_trials_only_when_orderly_with_the_gpu_done");
    assert_eq!(
        zap_after_an_end(&env, Stop::Requested, false),
        TrialState::Untried,
        "an orderly end"
    );
    assert_eq!(
        zap_after_an_end(&env, Stop::PresentFailed, false),
        TrialState::Quarantined,
        "a failed end"
    );
    assert_eq!(
        zap_after_an_end(&env, Stop::Requested, true),
        TrialState::Quarantined,
        "a loss at the orderly end"
    );
    env.finish();
}
