// SPDX-License-Identifier: GPL-3.0-or-later
//! The answers to IPC requests (m2-plan 4.9): from the compositor state (the version, the
//! census, the outputs, a reload of the configuration, a window's screenshot and its state:
//! judgment-log 149.8), and from what the loop data does for the requests that act
//! ([`IpcTarget`]): it changes the backend's outputs (their scale and power, O2b and O3; their
//! HDR, O8; their VRR mode, m5a-plan V3), tells what they run as (`output status`), and
//! restarts the supervised services (O3).

use std::ops::RangeInclusive;

use koke_color::ycbcr::{ChromaLocation, YcbcrCoefficients, YcbcrRange};
use koke_color::{
    AlphaMode, ImageDescription, NamedPrimaries, Nits, Primaries, Representation, ScanoutBlock,
    ScanoutEligibility, Tf,
};
use koke_geom::{Scale120, Transform};
use koke_ipc::{
    ErrorCode, FlickerMitigationMode, OutputSelector, PROTOCOL_VERSION, Request, Response,
    WindowSelector, reply,
};
use koke_render::FrameTimes;
use koke_resource::census::CensusSnapshot;
use koke_timing::{Early, FlickerPolicyMode, Start};

use super::blur_status::{BlurStatus, output_blur};
use super::decorations::{self, Mapped, ShowsDecorations};
use super::input_devices::input_devices;
use super::share;
use super::shell;
use crate::app::State;
use crate::app::census_keys::{CAPTURE_OFFSCREENS, CAPTURE_REDACTED_SCENES};
use crate::app::color::report::SurfaceRole;
use crate::app::config::ReloadError;
use crate::app::control::ControlError;
use crate::app::deferred::AppData;
use crate::app::effects::{Effect, Scope};
use crate::app::frame_counts::{Attempt, FrameCounts};
use crate::app::frame_times::RecentFrame;
use crate::app::input::report::DeviceReports;
use crate::app::output_change::{
    MirrorChange, OutputChange, OutputChangeError, OutputSet, PowerChange, ShownMirror,
    TestedOutputs,
};
use crate::app::output_config::ConfigureOutputsError;
use crate::app::outputs::{OutputEntry, Outputs};
use crate::app::policy::messages::NotSent;
use crate::app::policy::toplevel::TaskbarAction;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::redraw::DamageCause;
use crate::app::render_starts::{FrameStart, Replanned};
use crate::app::screenshot::{ShotRefusal, ShotStatus};
use crate::app::services::RestartError;
use crate::app::stats::{class_name, reason_name};
use crate::app::supervisor::{ServiceId, SupervisorError};
use crate::app::trial::{BuiltinEffect as _, Markers};
use crate::app::tty::color::{
    DEFAULT_REFERENCE_WHITE, MIN_RANGE, PEAK_RANGE, REFERENCE_WHITE_RANGE,
};
use crate::app::vrr::VrrReport;
use crate::capture::CursorMode;
use crate::config::LoadError;
use crate::drm_modifiers;
use crate::input::OutputId;
use crate::output::configure::{ConfigureError, DesiredColor, HeadId, Power};
use crate::output::vrr::VrrMode;
use crate::vk_smithay::renderer::capture::{CAPTURE_BUFFERS, CAPTURE_READBACK};
use crate::wm::groups::GroupId;

/// How far, in 120ths, a scale may be from the nearest one kokeWM shows and still be taken
/// as that one: the decimal digits of a 120th (1.3333 is 160/120, 1.333 is refused).
const SCALE_TOLERANCE: f64 = 0.005;

/// The loop data the requests that act go through (a backend's: `TtyApp`, `NestedApp`):
/// the compositor state, the outputs as the backend drives them, and the supervised
/// services. The IPC's sources call it inside the event loop, never inside a Wayland
/// request (m2-plan 3.20).
pub(crate) trait IpcTarget: AppData {
    /// Changes the monitor of one output as `change` says (kokectl's `output NAME scale` and
    /// `output NAME hdr`).
    fn change_output(&mut self, change: &OutputChange) -> Result<(), OutputChangeError>;

    /// Powers outputs on or off as `change` says (kokectl's `output NAME|* power`).
    fn power_outputs(&mut self, change: &PowerChange) -> Result<(), OutputChangeError>;

    /// Changes what one output mirrors as `change` says (kokectl's `output NAME mirror`).
    /// Unsupported unless a backend overrides it.
    fn mirror_output(&mut self, _change: &MirrorChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    /// The outputs that mirror another one. None unless a backend overrides it.
    fn mirrors(&self) -> Vec<ShownMirror> {
        Vec::new()
    }

    /// Restarts the supervised service `svc` (kokectl's `ime restart` and `policy
    /// restart`): its running instance is ended and the next starts once it is over.
    fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError>;

    /// The color `head` shows (kokectl's `outputs`), or switches to; SDR unless the
    /// backend drives HDR.
    fn output_color(&self, _head: HeadId) -> DesiredColor {
        DesiredColor::Sdr
    }

    /// Whether the session was launched with `--debug-allow-gpu-lost`: `debug gpu-lost` is
    /// refused otherwise (m3-plan Z2, 3 の 7). False unless a backend overrides it.
    fn allow_gpu_lost(&self) -> bool {
        false
    }

    /// Injects a GPU device loss (the `debug gpu-lost` entry): marks the renderer's device
    /// lost and runs the recovery. Only reached when [`allow_gpu_lost`](Self::allow_gpu_lost)
    /// is true.
    fn inject_gpu_lost(&mut self) {}

    /// Each driven output's latest frames with their GPU pass times read so far (`debug
    /// frames`, m3-plan Z3). None unless a backend overrides it.
    fn recent_frames(&mut self) -> Vec<(OutputId, Vec<RecentFrame>)> {
        Vec::new()
    }

    /// Each driven output's counts since its backend adopted it: what the loop's iterations
    /// asked of it and what its present attempts ended in (`debug frames`, judgment-log
    /// 146.3). None unless a backend overrides it.
    fn frame_counts(&self) -> Vec<(OutputId, FrameCounts)> {
        Vec::new()
    }

    /// The first `most` of the seat's input devices, and what each took (`input-devices`).
    /// None unless a backend reads devices itself (TTY).
    fn input_devices(&self, _most: usize) -> DeviceReports {
        DeviceReports::default()
    }

    /// The VRR of `head` (`output status`, m5a-plan 4.6); `None` where the backend drives
    /// no VRR (`output NAME vrr` is then refused). None unless a backend overrides it.
    fn vrr_status(&self, _head: HeadId) -> Option<VrrReport> {
        None
    }

    /// Per-output dedicated VRR pacing diagnostics (`debug vrr`). Empty unless a backend
    /// drives VRR (TTY).
    fn vrr_diagnostics(&self) -> Vec<(OutputId, reply::OutputVrrDiagnostics)> {
        Vec::new()
    }

    /// TESTs the outputs as the app wants them with `changes` on the whole display, without
    /// applying anything (`output test`, m5a-plan X2): each output the configuration lights,
    /// or why it does not pass. Unsupported unless a backend overrides it.
    fn test_outputs(
        &mut self,
        _changes: &[OutputChange],
    ) -> Result<TestedOutputs, OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    /// The client formats the renderer does not advertise because their start-up check did
    /// not finish (`output status`, J-2859). None unless a backend overrides it.
    fn unchecked_client_formats(&self) -> Vec<smithay::backend::allocator::Format> {
        Vec::new()
    }

    /// Each output's blur (`effects status`, m6-plan 4.3a "ぼかしの落とし"): what U8's
    /// `BlurGuard` says of it and the glasses' counts the render path told
    /// (`State::blur_status`).
    fn blur_status(&mut self) -> Vec<(OutputId, BlurStatus)> {
        self.state_mut().blur_status()
    }

    /// Ends the session at the end of this loop iteration, as the exit binding does (`session
    /// exit`). Returns whether it does: false unless a backend overrides it.
    fn end_session(&mut self) -> bool {
        false
    }

    /// The windows' decorations (`debug ui`, m6-plan 3 の 49): as the app's `State` holds
    /// them, with their counts (`None`: none, every window `unknown`).
    fn decorations(&mut self) -> Option<&dyn ShowsDecorations> {
        let state: &State = self.state_mut();
        Some(state)
    }
}

/// Answers `request` with `target`.
pub(crate) fn answer(target: &mut impl IpcTarget, request: Request) -> Response {
    match request {
        Request::Version => Response::ok(&reply::Version {
            compositor: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
        }),
        Request::DebugCensus => Response::ok(&census(&target.state_mut().census.snapshot())),
        Request::DebugGpuLost => inject_gpu_lost(target),
        Request::DebugFrames => Response::ok(&frames(target)),
        Request::DebugVrr => Response::ok(&debug_vrr(target)),
        Request::DebugCapture => Response::ok(&captures(target.state_mut())),
        Request::DebugSurfaces => Response::ok(&surfaces(target.state_mut())),
        Request::DebugSchedulerPredictive { on } => {
            target.state_mut().set_predictive(on);
            Response::ok(&reply::Scheduler {
                predictive: target.state_mut().predictive(),
            })
        }
        Request::DebugToplevels { focused } => toplevels(target.state_mut(), focused),
        Request::DebugUi { window, text_page } => debug_ui(target, window, text_page),
        Request::ToplevelList => Response::ok(&shell::toplevel_list(target.state_mut())),
        Request::ToplevelActivate { id } => {
            shell::toplevel_action(target.state_mut(), &id, TaskbarAction::Activate)
        }
        Request::ToplevelClose { id } => {
            shell::toplevel_action(target.state_mut(), &id, TaskbarAction::Close)
        }
        Request::ToplevelState { id, state, to } => {
            shell::toplevel_state(target.state_mut(), &id, state, to)
        }
        Request::ToplevelMove { id, x, y, output } => {
            shell::toplevel_request(target.state_mut(), &id, |state, id| {
                state.move_window(id, (x, y), output.as_deref())
            })
        }
        Request::ToplevelResize { id, width, height } => {
            shell::toplevel_request(target.state_mut(), &id, |state, id| {
                state.resize_window(id, (width, height))
            })
        }
        Request::ToplevelSend {
            id,
            workspace,
            output,
        } => shell::toplevel_request(target.state_mut(), &id, |state, id| {
            state.send_window(id, workspace.map(GroupId), output.as_deref())
        }),
        Request::ShareWindow { id } => share::window(target.state_mut(), &id),
        Request::ShareOutput { output } => share::output(target.state_mut(), output.as_deref()),
        Request::ShareNothing => share::nothing(target.state_mut()),
        Request::ShareStatus => Response::ok(&share::status(target.state_mut())),
        Request::SessionExit => shell::session_exit(target),
        Request::WorkspaceList => Response::ok(&shell::workspace_list(target.state_mut())),
        Request::WorkspaceActivate { id } => shell::workspace_activate(target.state_mut(), id),
        Request::EffectsStatus => Response::ok(&effects(target)),
        Request::EffectsReset { effect } => reset_effects(target, effect),
        // The connection takes it (`connection::Handler::subscribe`): one asked here, outside a
        // connection, has no stream to turn into.
        Request::Subscribe { .. } => Response::error(
            ErrorCode::Unsupported,
            "a subscription is served on a connection of its own",
        ),
        Request::Outputs => Response::ok(&outputs(target)),
        Request::ConfigReload => reload_config(target.state_mut()),
        Request::InputDevices => Response::ok(&input_devices(target)),
        Request::ShortcutsList => Response::ok(&target.state_mut().global_shortcuts_list()),
        Request::OutputScale {
            output,
            scale,
            save,
        } => change_scale(target, output, scale, save),
        Request::OutputHdr {
            output,
            on,
            sdr_white,
            peak,
            min,
            save,
        } => change_hdr(
            target,
            output,
            on,
            HdrLuminance {
                sdr_white,
                peak,
                min,
            },
            save,
        ),
        Request::OutputHdrToggle {
            output,
            sdr_white,
            peak,
            min,
            save,
        } => toggle_hdr(
            target,
            output,
            HdrLuminance {
                sdr_white,
                peak,
                min,
            },
            save,
        ),
        Request::OutputColor { output } => output_color(target.state_mut(), output),
        Request::OutputPower { output, on } => power(target, output, on),
        Request::OutputStatus => Response::ok(&output_status(target)),
        Request::OutputVrr { output, mode, save } => change_vrr(target, output, mode, save),
        Request::OutputVrrPacing {
            output,
            limiter,
            max_fps,
            headroom_hz,
            lfc_compensation,
            flicker,
            save,
        } => change_vrr_pacing(
            target,
            output,
            VrrPacingPatch {
                limiter,
                max_fps,
                headroom_hz,
                lfc_compensation,
                flicker,
                save,
            },
        ),
        Request::OutputMirror {
            output,
            source,
            save,
        } => target
            .mirror_output(&MirrorChange {
                output,
                source,
                save,
            })
            .map_or_else(output_error, |()| Response::ok(&())),
        Request::OutputTest { changes } => test_outputs(target, changes),
        Request::ImeRestart => restart(
            target,
            ServiceId::InputMethod,
            "kokeWM runs no input method to restart (see [ime])",
        ),
        Request::PolicyRestart => restart(
            target,
            ServiceId::PolicyHost,
            "kokeWM runs no policy process to restart (see [policy] source and host)",
        ),
        Request::PolicyMessage { name, body } => policy_message(target.state_mut(), name, body),
        Request::ScreenshotWindow { window, shadow } => {
            screenshot_window(target.state_mut(), window.as_deref(), shadow)
        }
        Request::ScreenshotStatus { ticket } => screenshot_status(target.state_mut(), &ticket),
    }
}

/// `screenshot window` (judgment-log 149.8): the ticket of a picture of `window` (the focused
/// one without it), with its theme's shadow if `shadow`; `not_found` for no such window,
/// `refused` when it cannot be taken now.
fn screenshot_window(state: &mut State, window: Option<&str>, shadow: bool) -> Response {
    match state.shoot_window(window, shadow) {
        Ok(ticket) => Response::ok(&reply::ScreenshotTicket {
            ticket: ticket.as_str().to_owned(),
        }),
        Err(ShotRefusal::NotFound(why)) => Response::error(ErrorCode::NotFound, why),
        Err(ShotRefusal::Refused(why)) => {
            tracing::info!(why, "a window screenshot is refused");
            Response::error(ErrorCode::Refused, why)
        }
    }
}

/// The state of `ticket`'s window shot: pending or written, `failed` with why, `not_found` for
/// a ticket that is not live (told once written or failed, or 30 s after it was issued).
fn screenshot_status(state: &mut State, ticket: &str) -> Response {
    match state.window_shot_status(ticket) {
        ShotStatus::Pending => Response::ok(&reply::ScreenshotStatus::Pending),
        ShotStatus::Written(written) => Response::ok(&reply::ScreenshotStatus::Written {
            path: written.path,
            width: written.width,
            height: written.height,
            scale: written.scale,
            dressed: written.dressed,
            undressed: written.undressed,
            ready: written.ready,
        }),
        ShotStatus::Failed(why) => Response::error(ErrorCode::Failed, why),
        ShotStatus::NotFound => {
            Response::error(ErrorCode::NotFound, "no window shot has that ticket")
        }
    }
}

/// `debug gpu-lost`: injects a device loss, or refuses it (`unsupported`) when the session
/// was not launched with `--debug-allow-gpu-lost` (m3-plan Z2, 3 の 7). The injection runs
/// the recovery synchronously, so the answer is sent once it has started.
fn inject_gpu_lost(target: &mut impl IpcTarget) -> Response {
    if !target.allow_gpu_lost() {
        return Response::error(
            ErrorCode::Unsupported,
            "kokeWM was not launched with --debug-allow-gpu-lost",
        );
    }
    target.inject_gpu_lost();
    Response::ok(&())
}

/// `debug frames`: each driven output's latest frames by its connector name, in the order of
/// the outputs table (m3-plan Z3), with its counts if its backend keeps them (judgment-log
/// 146.3).
fn frames(target: &mut impl IpcTarget) -> reply::Frames {
    let recent = target.recent_frames();
    let counts = target.frame_counts();
    let state = target.state_mut();
    let reverted = state
        .effects()
        .reverted()
        .map(|(effect, kind)| reply::RevertedEffect {
            name: effect.name().into(),
            pass: kind.name().into(),
        })
        .collect();
    let outputs = &state.outputs;
    let bindings = &state.output_bindings;
    reply::Frames {
        reverted,
        outputs: outputs
            .iter()
            .filter_map(|(id, entry)| {
                let (_, frames) = recent.iter().find(|(r, _)| *r == id)?;
                let counts = counts.iter().find(|(c, _)| *c == id);
                Some(reply::OutputFrames {
                    name: entry.identity.connector.clone(),
                    frames: frames.iter().map(frame_time).collect(),
                    counts: counts.map(|(_, c)| output_counts(id, c, bindings.live(id))),
                })
            })
            .collect(),
    }
}

/// Output `id`'s counts as `debug frames` tells them, with the `wl_output`s its clients hold
/// now.
fn output_counts(id: OutputId, c: &FrameCounts, wl_outputs: u64) -> reply::OutputCounts {
    reply::OutputCounts {
        output_id: id.0,
        iterations: c.iterations(),
        asks: reply::Asks {
            damaged: c.damaged(),
            commit: c.damaged_by(DamageCause::Commit),
            destroyed: c.damaged_by(DamageCause::Destroyed),
            scene: c.damaged_by(DamageCause::Scene),
            moved: c.damaged_by(DamageCause::Moved),
            cursor: c.damaged_by(DamageCause::Cursor),
            scanout: c.damaged_by(DamageCause::Scanout),
            rebuilt: c.damaged_by(DamageCause::Rebuilt),
            debug_scene: c.damaged_by(DamageCause::DebugScene),
            animating: c.animating(),
            callbacks: c.callbacks(),
        },
        attempts: reply::Attempts {
            submitted: c.attempts(Attempt::Submitted),
            skipped: c.attempts(Attempt::Skipped),
            captured: c.attempts(Attempt::Captured),
            failed: c.attempts(Attempt::Failed),
        },
        wl_outputs,
    }
}

/// `effects status` (m4-plan G7, G8): how the trial markers are kept, what is known of
/// every heavy effect, the budget's windows by their kinds and outputs, and each output's
/// blur (M6) in the order of the outputs table.
fn effects(target: &mut impl IpcTarget) -> reply::Effects {
    let blurs = target.blur_status();
    let state = target.state_mut();
    let now = koke_time::Clock::now(&state.clock);
    let blur = state
        .outputs
        .iter()
        .filter_map(|(id, entry)| {
            let (_, status) = blurs.iter().find(|(b, _)| *b == id)?;
            Some(output_blur(entry.identity.connector.clone(), status, now))
        })
        .collect();
    let gate = state.effects();
    let (markers, build) = gate.markers();
    let (markers, markers_off) = match markers {
        Markers::On => ("on", String::new()),
        Markers::Bypassed => ("bypassed", String::new()),
        Markers::Off(why) => ("off", why.to_string()),
    };
    let nanos = |d: std::time::Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
    reply::Effects {
        markers: markers.into(),
        markers_off,
        build: build.unwrap_or_default().into(),
        effects: effect_states(state),
        blur,
        windows: gate
            .windows(koke_time::Clock::now(&state.clock))
            .into_iter()
            .map(|window| {
                let kind = window.scope.kind();
                let output = match window.scope {
                    Scope::Device(_) => String::new(),
                    Scope::Output(_, id) => state
                        .outputs
                        .get(id)
                        .map(|entry| entry.identity.connector.clone())
                        .unwrap_or_default(),
                };
                reply::BudgetWindow {
                    pass: kind.name().into(),
                    output,
                    declaration: String::new(),
                    budget_ns: nanos(kind.budget()),
                    submissions: window.submissions as u64,
                    over: window.over as u64,
                }
            })
            .chain(crate::app::effects::declared::cpu_windows_reply(
                &state.cpu_windows(),
            ))
            .collect(),
        stopped: crate::app::effects::declared::stopped_reply(&state.cpu_stops(), |declaration| {
            state.declared_stands_for(declaration)
        }),
        source: state.effect_source().name().into(),
        copy: state
            .declared_copy_counts()
            .map(|counts| reply::DeclaredCopy {
                disabled: counts.disabled,
                bytes: counts.bytes,
                writes: counts.writes,
                unusable: counts.unusable,
                too_large: counts.too_large,
                failed: counts.failed,
            }),
        simulation_source: state.simulation_source_name().into(),
        simulations: state.simulations_status(),
        forced_rests: state.simulation_forced_rests(),
        overview_sends: state.overview_sends().0,
        overview_sends_not_sent: state.overview_sends().1,
        overview_source: state.overview_source_name().into(),
        overviews: state.overview_modes_status(),
        shaders: super::shaders::shader_states(state.shader_rows(), &gate.quarantined_shaders()),
    }
}

/// Every heavy effect's trial and budget revert, as `effects status` and the subscribers'
/// `effect` events tell them.
pub(super) fn effect_states(state: &State) -> Vec<reply::EffectState> {
    state
        .effects()
        .status()
        .into_iter()
        .map(|status| reply::EffectState {
            name: status.effect.name().into(),
            trial: super::shaders::trial_name(status.trial).into(),
            reverted: status.reverted.map(|kind| kind.name().into()),
        })
        .collect()
}

/// `effects reset [EFFECT]`: the effect (every effect and every user shader without one) comes
/// out of its quarantine and its budget's revert; answers with the status after it, or `not_found`
/// for a name that is no heavy effect's.
fn reset_effects(target: &mut impl IpcTarget, effect: Option<String>) -> Response {
    let effect = match effect.as_deref().map(Effect::from_name) {
        None => None,
        Some(Some(effect)) => Some(effect),
        Some(None) => {
            let names: Vec<&str> = Effect::ALL.iter().map(|e| e.name()).collect();
            return Response::error(
                ErrorCode::NotFound,
                format!(
                    "no heavy effect is named so (they are {})",
                    names.join(", ")
                ),
            );
        }
    };
    if effect.is_none() {
        target.state_mut().reset_cpu_watch();
    }
    target.state_mut().reset_effects(effect);
    Response::ok(&effects(target))
}

/// `debug toplevels [--focused]` (m3-plan T1): the mapped toplevels by the identifiers the
/// toplevel list tells and their app_ids, never their titles, in the order they mapped; the
/// focused one alone, or `not_found` when none has the focus.
fn toplevels(state: &mut State, focused: bool) -> Response {
    state.refresh_published();
    let list = state.toplevel_list();
    let toplevels: Vec<reply::Toplevel> = list
        .list()
        .iter()
        .filter(|toplevel| !focused || toplevel.state.focused)
        .map(|toplevel| reply::Toplevel {
            id: list.identifier(toplevel.id),
            app_id: toplevel.app_id.clone(),
            content_type: list
                .window(toplevel.id)
                .map_or("none", |window| state.content_type_name(window))
                .into(),
        })
        .collect();
    if focused && toplevels.is_empty() {
        return Response::error(ErrorCode::NotFound, "no window has the focus");
    }
    Response::ok(&reply::Toplevels { toplevels })
}

/// `debug ui [WINDOW]` (m6-plan 3 の 49): every mapped toplevel in the order they mapped,
/// by the identifiers of `debug toplevels`, with what its decoration shows and the counts;
/// with `window`, that one alone and the page `text_page` of its text form (the first without
/// one), as [`decorations::answer`] says.
fn debug_ui(
    target: &mut impl IpcTarget,
    window: Option<WindowSelector>,
    text_page: Option<koke_ipc::TextPage>,
) -> Response {
    let state = target.state_mut();
    let window = match window {
        Some(WindowSelector::Focused) => match shell::focused(state) {
            Ok(id) => Some(id),
            Err(missing) => return missing,
        },
        Some(WindowSelector::Id(id)) => Some(id),
        None => None,
    };
    state.refresh_published();
    let list = state.toplevel_list();
    let toplevels: Vec<Mapped> = list
        .list()
        .iter()
        .map(|toplevel| Mapped {
            id: list.identifier(toplevel.id),
            app_id: toplevel.app_id.clone(),
            window: list.window(toplevel.id),
        })
        .collect();
    decorations::answer(target.decorations(), toplevels, window, text_page)
}

/// `debug capture` (m3-plan C4): the capture sessions now, in the order they started, by
/// what they capture, their sinks and their clients' pids and executables, never a title;
/// and the bytes the captures hold (their own images, offscreens and readbacks).
fn captures(state: &mut State) -> reply::Captures {
    state.refresh_published();
    let sessions = state
        .capture_sessions()
        .into_iter()
        .map(|info| {
            let (width, height) = info.size.unwrap_or_default();
            reply::CaptureSession {
                id: info.id,
                source: info.source.into(),
                target: info.target,
                sink: info.sink.into(),
                pid: info.process.pid,
                exe: info
                    .process
                    .exe
                    .map(|exe| exe.display().to_string())
                    .unwrap_or_default(),
                cursor: match info.cursor {
                    CursorMode::Hidden => "hidden",
                    CursorMode::Embedded => "embedded",
                    CursorMode::Metadata => "metadata",
                }
                .into(),
                width,
                height,
                path: info.path.unwrap_or_default().into(),
                interval_ns: info
                    .interval
                    .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)),
                frames: info.delivered,
                missed: info.missed,
                late: info.late,
                hdr_clipped: info.hdr_clipped,
                hdr_tonemapped_frames: info.hdr_tonemapped,
            }
        })
        .collect();
    let snapshot = state.census.snapshot();
    let buffer_bytes = [
        CAPTURE_BUFFERS,
        CAPTURE_READBACK,
        CAPTURE_OFFSCREENS,
        CAPTURE_REDACTED_SCENES,
    ]
    .into_iter()
    .map(|key| snapshot.bytes(key))
    .sum();
    reply::Captures {
        sessions,
        buffer_bytes,
    }
}

/// `debug surfaces` (m5b-plan 7.1 s10-mpv, 7.2 s10-yuv): each mapped toplevel's surfaces by
/// the toplevel list's identifier and app_id, never a title, with the color kokeWM applies
/// to each.
fn surfaces(state: &mut State) -> reply::Surfaces {
    let colors = state.toplevel_surface_colors();
    let list = state.toplevel_list();
    let surfaces = colors
        .into_iter()
        .map(|surface| {
            let color = surface.color;
            let modifier = color
                .format
                .and_then(|f| f.modifier)
                .map(|m| (u64::from(m), drm_modifiers::name(m)));
            reply::SurfaceColor {
                toplevel: list.identifier(surface.toplevel),
                app_id: surface.app_id,
                role: match surface.role {
                    SurfaceRole::Toplevel => "toplevel",
                    SurfaceRole::Subsurface => "subsurface",
                }
                .into(),
                format: color.format.map(|f| f.fourcc.to_string()),
                modifier: modifier.as_ref().map(|(value, _)| *value),
                modifier_name: modifier
                    .and_then(|(_, name)| name)
                    .map(std::borrow::Cow::into_owned),
                description: color.description.as_ref().map(surface_description),
                representation: representation(&color.representation),
                decoded: color.decoded,
                scanout: color.scanout.map_or_else(
                    || "no-buffer".to_owned(),
                    |scanout| match scanout {
                        ScanoutEligibility::Eligible => "eligible".to_owned(),
                        ScanoutEligibility::Ineligible(block) => format!(
                            "composited:{}",
                            match block {
                                ScanoutBlock::Format => "format",
                                ScanoutBlock::Alpha => "alpha",
                                ScanoutBlock::Representation => "representation",
                                ScanoutBlock::ColorManaged => "color-managed",
                                ScanoutBlock::OutputEncode => "output-encode",
                            }
                        ),
                    },
                ),
            }
        })
        .collect();
    reply::Surfaces { surfaces }
}

/// A surface's image description as `debug surfaces` tells it.
fn surface_description(description: &ImageDescription) -> reply::SurfaceDescription {
    let luminance = description.luminance();
    reply::SurfaceDescription {
        tf: tf_name(description.tf()).into(),
        primaries_named: description
            .named_primaries()
            .map(|name| primaries_name(name).into()),
        primaries: chromaticities(&description.primaries()),
        luminance: reply::SignalLuminance {
            min: luminance.black().get(),
            max: luminance.unit().get(),
            reference: luminance.reference_white().get(),
        },
        mastering_primaries: description
            .mastering_primaries()
            .as_ref()
            .map(chromaticities),
        mastering_luminance: description
            .mastering_luminance()
            .map(|m| reply::TargetLuminance {
                min: m.min().get(),
                max: m.max().get(),
            }),
        max_cll: description.max_cll().map(Nits::get),
        max_fall: description.max_fall().map(Nits::get),
    }
}

/// A surface's color-representation metadata as `debug surfaces` tells it.
fn representation(r: &Representation) -> reply::SurfaceRepresentation {
    reply::SurfaceRepresentation {
        alpha: match r.alpha {
            AlphaMode::PremultipliedElectrical => "premultiplied_electrical",
            AlphaMode::PremultipliedOptical => "premultiplied_optical",
            AlphaMode::Straight => "straight",
        }
        .into(),
        coefficients: r.ycbcr.map(|model| {
            match model.coefficients {
                YcbcrCoefficients::Identity => "identity",
                YcbcrCoefficients::Bt601 => "bt601",
                YcbcrCoefficients::Bt709 => "bt709",
                YcbcrCoefficients::Bt2020 => "bt2020",
            }
            .into()
        }),
        range: r.ycbcr.map(|model| {
            match model.range {
                YcbcrRange::Full => "full",
                YcbcrRange::Limited => "limited",
            }
            .into()
        }),
        chroma_location: r.chroma_location.map(|location| {
            match location {
                ChromaLocation::Type0 => "type_0",
                ChromaLocation::Type1 => "type_1",
                ChromaLocation::Type2 => "type_2",
                ChromaLocation::Type3 => "type_3",
                ChromaLocation::Type4 => "type_4",
                ChromaLocation::Type5 => "type_5",
            }
            .into()
        }),
    }
}

/// The chromaticities of `p` as the replies give them.
fn chromaticities(p: &Primaries) -> reply::Chromaticities {
    reply::Chromaticities {
        red: p.red(),
        green: p.green(),
        blue: p.blue(),
        white: p.white(),
    }
}

fn presentation_timing(frame: &RecentFrame) -> Option<reply::FrameTiming> {
    use crate::app::frame_times::Flip;
    use koke_ipc::reply::FlipState;
    use koke_timing::Grid;

    let timing = frame.timing?;
    let nanos = |d: std::time::Duration| u64::try_from(d.as_nanos()).ok();
    let (state, flip, interval) = match timing.flip {
        Flip::Pending => (FlipState::Pending, None, None),
        Flip::Measured { at, interval } => (FlipState::Measured, Some(at), interval),
        Flip::InvalidOrder => (FlipState::InvalidOrder, None, None),
        Flip::NoTimestamp => (FlipState::NoTimestamp, None, None),
        Flip::Reset => (FlipState::Reset, None, None),
        Flip::Failed => (FlipState::Failed, None, None),
    };
    let t_flip_ns = flip.and_then(|at| nanos(at.since_origin()));
    let target_deviation_ns = frame.start.and_then(|start| {
        if timing.vrr != Some(false) || !matches!(start.record.grid, Grid::Fixed { .. }) {
            return None;
        }
        let target = nanos(start.record.planned.target.since_origin())?;
        i64::try_from(i128::from(t_flip_ns?) - i128::from(target)).ok()
    });
    let until_submit = |at| timing.submit.checked_duration_since(at).and_then(nanos);
    Some(reply::FrameTiming {
        state,
        t_client_commit_ns: timing.commit.and_then(|at| nanos(at.since_origin())),
        t_submit_ns: nanos(timing.submit.since_origin())?,
        commit_to_submit_ns: timing
            .commit
            .filter(|&at| at <= frame.t_render)
            .and_then(until_submit),
        render_to_submit_ns: until_submit(frame.t_render),
        t_flip_ns,
        submit_to_flip_ns: flip
            .and_then(|at| at.checked_duration_since(timing.submit))
            .and_then(nanos),
        interval_ns: interval.and_then(nanos),
        target_deviation_ns,
        vrr: timing.vrr,
    })
}

/// A frame's line of `debug frames` (m5a-plan 3 の 25): its id (none for captures submitted
/// without a frame), and its GPU point and pass times, or `NoWork` for a frame without GPU
/// work.
fn frame_time(frame: &RecentFrame) -> reply::FrameTime {
    let nanos = |d: std::time::Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
    let t_render_ns = nanos(frame.t_render.since_origin());
    let id = frame.frame.map(|id| id.0);
    let start = frame.start.as_ref().map(frame_start);
    let Some(gpu) = frame.gpu else {
        return reply::FrameTime {
            frame: id,
            point: None,
            t_render_ns,
            timing: presentation_timing(frame),
            gpu: reply::GpuTime::NoWork,
            start,
        };
    };
    reply::FrameTime {
        frame: id,
        point: Some(gpu.point.get()),
        t_render_ns,
        timing: presentation_timing(frame),
        start,
        gpu: match gpu.times {
            FrameTimes::Pending => reply::GpuTime::Pending,
            FrameTimes::Unknown => reply::GpuTime::Unknown,
            FrameTimes::Measured(t) => reply::GpuTime::Measured {
                upload_ns: nanos(t.upload),
                scene_ns: nanos(t.scene),
                backdrop_ns: nanos(t.backdrop),
                encode_ns: nanos(t.encode),
                capture_ns: nanos(t.capture),
                snapshot_ns: t.snapshot.map(nanos),
                layer_ns: t.layer.map(nanos),
                mip_gen_ns: t.mip_gen.map(nanos),
                post_ns: t.post.map(nanos),
                blur_ns: t.blur.map(nanos),
            },
        },
    }
}

/// How a frame's start was planned, as `debug frames` tells it (m5a-plan 4.7).
fn frame_start(start: &FrameStart) -> reply::FrameStart {
    let nanos = |d: std::time::Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
    let record = &start.record;
    let (reason, offset_ns) = match record.planned.start {
        Start::At(t) => (
            "planned".to_owned(),
            Some(nanos(t.saturating_duration_since(record.decided))),
        ),
        Start::Now(reason) => (reason_name(reason).to_owned(), None),
    };
    let (replan, late_ns) = match start.replan {
        None => (None, None),
        Some(Replanned::Late(late)) => (Some("late".to_owned()), Some(nanos(late))),
        Some(Replanned::Early(why)) => {
            let why = match why {
                Early::EffectStarted => "effect-started",
                Early::NewPathKind => "new-path-kind",
                Early::CaptureStarted => "capture-started",
            };
            (Some(format!("early:{why}")), None)
        }
    };
    reply::FrameStart {
        target_ns: nanos(record.planned.target.since_origin()),
        class: class_name(record.class).to_owned(),
        estimate_ns: record.estimate.map(nanos),
        reason,
        offset_ns,
        overload: record.planned.overload,
        replan,
        late_ns,
    }
}

/// `output NAME scale SCALE [--save]`: the change of the monitor's scale, refused before
/// anything is asked when kokeWM cannot show the scale exactly.
fn change_scale(target: &mut impl IpcTarget, output: String, scale: f64, save: bool) -> Response {
    let scale = match exact_scale(scale) {
        Ok(scale) => scale,
        Err(why) => return Response::error(ErrorCode::Refused, why),
    };
    let change = OutputChange {
        output,
        settings: OutputSettings {
            scale: Some(scale),
            ..OutputSettings::default()
        },
        save,
    };
    target
        .change_output(&change)
        .map_or_else(output_error, |()| Response::ok(&()))
}

/// The scale of `value`, which must be a whole number of 120ths (within
/// [`SCALE_TOLERANCE`]) within what kokeWM shows; otherwise why not.
fn exact_scale(value: f64) -> Result<Scale120, String> {
    let scale = Scale120::from_f64_rounded(value)
        .map_err(|e| format!("kokeWM does not show scale {value}: {e}"))?;
    let per_one = f64::from(Scale120::ONE.wire().get());
    if (value * per_one - f64::from(scale.wire().get())).abs() > SCALE_TOLERANCE {
        return Err(format!(
            "kokeWM cannot show scale {value} exactly (scales are whole 120ths); the nearest is {}",
            scale.as_f64()
        ));
    }
    Ok(scale)
}

/// The luminance an `output_hdr` request sets, in cd/m², each if given.
struct HdrLuminance {
    sdr_white: Option<f64>,
    peak: Option<f64>,
    min: Option<f64>,
}

/// `output NAME hdr on|off [--sdr-white N] [--peak N] [--min N] [--save]` (m2-plan O8,
/// m5b-plan W6): the change of the monitor's color, HDR10 or SDR, and of its SDR white and
/// its display's peak and minimum when given (kept for HDR when given with `off`); refused
/// before anything is asked for a luminance kokeWM does not take. The answer comes once the
/// switch has started: one that fails on its way rolls back to the color the monitor had (a
/// WARN), and the next change starts from that.
fn change_hdr(
    target: &mut impl IpcTarget,
    output: String,
    on: bool,
    luminance: HdrLuminance,
    save: bool,
) -> Response {
    let peak = |cd| in_range("peak", cd, &PEAK_RANGE);
    let min = |cd| in_range("minimum", cd, &MIN_RANGE);
    let taken = luminance
        .sdr_white
        .map(reference_white)
        .transpose()
        .and_then(|white| {
            Ok((
                white,
                luminance.peak.map(peak).transpose()?,
                luminance.min.map(min).transpose()?,
            ))
        });
    let (sdr_white, peak, min) = match taken {
        Ok(taken) => taken,
        Err(why) => return Response::error(ErrorCode::Refused, why),
    };
    let change = OutputChange {
        output,
        settings: OutputSettings {
            hdr: Some(on),
            sdr_white,
            peak,
            min,
            ..OutputSettings::default()
        },
        save,
    };
    target
        .change_output(&change)
        .map_or_else(output_error, |()| Response::ok(&()))
}

/// `output NAME hdr toggle [--sdr-white N] [--peak N] [--min N] [--save]` (m5b-plan H1a):
/// [`change_hdr`] to HDR10 of a monitor that shows SDR, to SDR of one that shows HDR (the
/// color `outputs` tells, [`IpcTarget::output_color`]); `not_found` for an output that shows
/// nothing.
fn toggle_hdr(
    target: &mut impl IpcTarget,
    output: String,
    luminance: HdrLuminance,
    save: bool,
) -> Response {
    let head = target
        .state_mut()
        .outputs
        .iter()
        .find(|(_, entry)| entry.identity.connector == output)
        .map(|(_, entry)| entry.head);
    let Some(head) = head else {
        return output_error(OutputChangeError::UnknownOutput(output));
    };
    let on = !matches!(target.output_color(head), DesiredColor::Hdr(_));
    change_hdr(target, output, on, luminance, save)
}

/// `output NAME color` (m5b-plan Q4, s10-check): the image description color-managed clients
/// are told the output shows; `not_found` for an output that shows nothing.
fn output_color(state: &mut State, output: String) -> Response {
    let description = state
        .outputs
        .iter()
        .find(|(_, entry)| entry.identity.connector == output)
        .and_then(|(id, _)| state.output_color_description(id));
    let Some(description) = description else {
        return output_error(OutputChangeError::UnknownOutput(output));
    };
    let luminance = description.luminance();
    let target = description
        .mastering_primaries()
        .unwrap_or_else(|| description.primaries());
    let (min, max) = description
        .mastering_luminance()
        .map_or((luminance.black().get(), luminance.unit().get()), |m| {
            (m.min().get(), m.max().get())
        });
    Response::ok(&reply::OutputColor {
        name: output,
        tf: tf_name(description.tf()).into(),
        primaries_named: description
            .named_primaries()
            .map(|name| primaries_name(name).into()),
        primaries: chromaticities(&description.primaries()),
        luminance: reply::SignalLuminance {
            min: luminance.black().get(),
            max: luminance.unit().get(),
            reference: luminance.reference_white().get(),
        },
        target_primaries: chromaticities(&target),
        target_luminance: reply::TargetLuminance { min, max },
        target_max_cll: description.max_cll().map(Nits::get),
        target_max_fall: description.max_fall().map(Nits::get),
    })
}

/// The name color-management-v1 gives `tf`.
fn tf_name(tf: Tf) -> &'static str {
    match tf {
        Tf::Gamma22 => "gamma22",
        Tf::Srgb => "srgb",
        Tf::CompoundPower24 => "compound_power_2_4",
        Tf::Bt1886 => "bt1886",
        Tf::ExtLinear => "ext_linear",
        Tf::St2084Pq => "st2084_pq",
    }
}

/// The name color-management-v1 gives `name`.
fn primaries_name(name: NamedPrimaries) -> &'static str {
    match name {
        NamedPrimaries::Srgb => "srgb",
        NamedPrimaries::Bt2020 => "bt2020",
        NamedPrimaries::DciP3 => "dci_p3",
        NamedPrimaries::DisplayP3 => "display_p3",
    }
}

/// The SDR white of `cd_per_m2`, which must be within [`REFERENCE_WHITE_RANGE`]; otherwise
/// why not.
fn reference_white(cd_per_m2: f64) -> Result<Nits, String> {
    REFERENCE_WHITE_RANGE
        .contains(&cd_per_m2)
        .then(|| Nits::new(cd_per_m2).ok())
        .flatten()
        .ok_or_else(|| {
            format!(
                "kokeWM does not take SDR white {cd_per_m2} cd/m²: it takes {} to {}",
                REFERENCE_WHITE_RANGE.start(),
                REFERENCE_WHITE_RANGE.end()
            )
        })
}

/// The display's `what` luminance of `cd_per_m2`, which must be within `range`; otherwise
/// why not.
fn in_range(what: &str, cd_per_m2: f64, range: &RangeInclusive<f64>) -> Result<Nits, String> {
    range
        .contains(&cd_per_m2)
        .then(|| Nits::new(cd_per_m2).ok())
        .flatten()
        .ok_or_else(|| {
            format!(
                "kokeWM does not take a {what} of {cd_per_m2} cd/m²: it takes {} to {}",
                range.start(),
                range.end()
            )
        })
}

/// `output NAME|* power on|off`.
fn power(target: &mut impl IpcTarget, output: OutputSelector, on: bool) -> Response {
    let change = PowerChange {
        outputs: match output {
            OutputSelector::All => OutputSet::All,
            OutputSelector::Named(name) => OutputSet::One(name),
        },
        power: if on { Power::On } else { Power::Off },
    };
    target
        .power_outputs(&change)
        .map_or_else(output_error, |()| Response::ok(&()))
}

/// `output test [NAME=SETTING…]` (m5a-plan X2): the changes as changes of the outputs'
/// settings, never saved; each output the configuration lights, or why not.
fn test_outputs(target: &mut impl IpcTarget, changes: Vec<koke_ipc::OutputTestChange>) -> Response {
    let changes: Vec<OutputChange> = changes
        .into_iter()
        .map(|change| OutputChange {
            output: change.output,
            settings: OutputSettings {
                enabled: change.enabled,
                mode: change.mode.map(|mode| ModeSpec {
                    width: mode.width,
                    height: mode.height,
                    refresh_mhz: mode.refresh_mhz,
                }),
                hdr: change.hdr,
                ..OutputSettings::default()
            },
            save: false,
        })
        .collect();
    match target.test_outputs(&changes) {
        Ok(tested) => Response::ok(&reply::TestedOutputs {
            outputs: tested
                .outputs
                .into_iter()
                .map(|output| reply::TestedOutput {
                    name: output.output,
                    mode: reply::Mode {
                        width: output.mode.size.w(),
                        height: output.mode.size.h(),
                        refresh_mhz: Some(output.mode.refresh_mhz),
                    },
                    hdr: output.hdr,
                    format: output.format.code.to_string(),
                    modifier: u64::from(output.format.modifier),
                })
                .collect(),
        }),
        Err(e) => output_error(e),
    }
}

/// `output status` (m5a-plan 4.6): each output's VRR, in the order of the outputs table;
/// then the client formats left unchecked (J-2859).
fn output_status(target: &mut impl IpcTarget) -> reply::OutputStatuses {
    let outputs: Vec<(String, HeadId)> = target
        .state_mut()
        .outputs
        .iter()
        .map(|(_, entry)| (entry.identity.connector.clone(), entry.head))
        .collect();
    reply::OutputStatuses {
        outputs: outputs
            .into_iter()
            .map(|(name, head)| reply::OutputStatus {
                name,
                vrr: target.vrr_status(head).map_or_else(
                    || reply::VrrStatus {
                        mode: VrrMode::Off.name().into(),
                        unsupported: Some("kokeWM drives VRR only on a TTY".into()),
                        range: None,
                        wanted: false,
                        applied: None,
                        engaged: None,
                        needs_modeset: false,
                    },
                    |report| reply::VrrStatus {
                        mode: report.mode.name().into(),
                        unsupported: report.unsupported,
                        range: report.range,
                        wanted: report.wanted,
                        applied: report.applied,
                        engaged: report.engaged.map(|why| why.name().into()),
                        needs_modeset: report.needs_modeset,
                    },
                ),
            })
            .collect(),
        unchecked_client_formats: target
            .unchecked_client_formats()
            .into_iter()
            .map(|f| reply::ClientFormatPair {
                format: f.code.to_string(),
                modifier: u64::from(f.modifier),
            })
            .collect(),
    }
}

/// `output NAME vrr off|on-demand|always [--save]` (m5a-plan 4.6, J-1339): the change of the
/// monitor's VRR mode, which asks nothing of KMS but of the VRR policy; refused where the
/// backend drives no VRR.
fn change_vrr(
    target: &mut impl IpcTarget,
    output: String,
    mode: koke_ipc::VrrMode,
    save: bool,
) -> Response {
    let head = target
        .state_mut()
        .outputs
        .iter()
        .find(|(_, entry)| entry.identity.connector == output)
        .map(|(_, entry)| entry.head);
    if head.is_some_and(|head| target.vrr_status(head).is_none()) {
        return Response::error(ErrorCode::Unsupported, "kokeWM drives VRR only on a TTY");
    }
    let mode = match mode {
        koke_ipc::VrrMode::Off => VrrMode::Off,
        koke_ipc::VrrMode::OnDemand => VrrMode::OnDemand,
        koke_ipc::VrrMode::Always => VrrMode::Always,
    };
    let change = OutputChange {
        output,
        settings: OutputSettings {
            vrr: Some(mode),
            ..OutputSettings::default()
        },
        save,
    };
    target
        .change_output(&change)
        .map_or_else(output_error, |()| Response::ok(&()))
}

struct VrrPacingPatch {
    limiter: Option<bool>,
    max_fps: Option<f64>,
    headroom_hz: Option<f64>,
    lfc_compensation: Option<bool>,
    flicker: Option<FlickerMitigationMode>,
    save: bool,
}

/// `output NAME pacing ... [--save]`: updates opt-in VRR pacing controls on one output.
/// Refused on backends that drive no VRR or when values are out of range.
fn change_vrr_pacing(
    target: &mut impl IpcTarget,
    output: String,
    patch: VrrPacingPatch,
) -> Response {
    let head = target
        .state_mut()
        .outputs
        .iter()
        .find(|(_, entry)| entry.identity.connector == output)
        .map(|(_, entry)| entry.head);
    if head.is_some_and(|head| target.vrr_status(head).is_none()) {
        return Response::error(ErrorCode::Unsupported, "kokeWM drives VRR only on a TTY");
    }
    if patch.limiter.is_none()
        && patch.max_fps.is_none()
        && patch.headroom_hz.is_none()
        && patch.lfc_compensation.is_none()
        && patch.flicker.is_none()
    {
        return Response::error(ErrorCode::Refused, "missing pacing settings");
    }
    let parse_hz = |name: &str, value: f64, range: RangeInclusive<f64>| -> Result<u32, Response> {
        if !value.is_finite() || !range.contains(&value) {
            return Err(Response::error(
                ErrorCode::Refused,
                format!(
                    "{name} {value} Hz is outside {}..={}",
                    range.start(),
                    range.end()
                ),
            ));
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "validated finite non-negative Hz within range"
        )]
        let mhz = (value * 1000.0).round() as u32;
        Ok(mhz)
    };
    let vrr_max_fps_mhz = match patch.max_fps {
        Some(hz) => match parse_hz("max-fps", hz, 1.0..=1000.0) {
            Ok(mhz) => Some(mhz),
            Err(resp) => return resp,
        },
        None => None,
    };
    let vrr_headroom_mhz = match patch.headroom_hz {
        Some(hz) => match parse_hz("headroom", hz, 0.0..=60.0) {
            Ok(mhz) => Some(mhz),
            Err(resp) => return resp,
        },
        None => None,
    };
    let vrr_flicker = patch.flicker.map(|m| match m {
        FlickerMitigationMode::Off => FlickerPolicyMode::Off,
        FlickerMitigationMode::Clamp => FlickerPolicyMode::Clamp,
        FlickerMitigationMode::HoldFixed => FlickerPolicyMode::HoldFixed,
    });
    let change = OutputChange {
        output,
        settings: OutputSettings {
            vrr_limiter: patch.limiter,
            vrr_max_fps_mhz,
            vrr_headroom_mhz,
            vrr_lfc_compensation: patch.lfc_compensation,
            vrr_flicker,
            ..OutputSettings::default()
        },
        save: patch.save,
    };
    target
        .change_output(&change)
        .map_or_else(output_error, |()| Response::ok(&()))
}

/// `debug vrr`: per-output dedicated VRR pacing diagnostics in the outputs table's order.
fn debug_vrr(target: &mut impl IpcTarget) -> reply::VrrDiagnostics {
    let entries = target.vrr_diagnostics();
    let outputs = &target.state_mut().outputs;
    reply::VrrDiagnostics {
        outputs: outputs
            .iter()
            .filter_map(|(id, _)| {
                entries
                    .iter()
                    .find(|(diag_id, _)| *diag_id == id)
                    .map(|(_, diag)| diag.clone())
            })
            .collect(),
    }
}

/// Why a change of the outputs did not happen, with its code: an output that is not there
/// is `not_found`, a backend that cannot do it `unsupported`, a change that went wrong on
/// the way (some heads off, or not saved) `failed`, and the rest `refused`.
fn output_error(error: OutputChangeError) -> Response {
    let code = match &error {
        OutputChangeError::Unsupported
        | OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Unsupported)) => {
            ErrorCode::Unsupported
        }
        OutputChangeError::UnknownOutput(_) => ErrorCode::NotFound,
        OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Configure(
            ConfigureError::RollbackFailed { .. },
        )))
        | OutputChangeError::NotSaved(_)
        | OutputChangeError::Untested(_) => ErrorCode::Failed,
        OutputChangeError::StepsRefused(steps)
            if steps
                .iter()
                .all(|step| matches!(step.error, ControlError::Unsupported)) =>
        {
            ErrorCode::Unsupported
        }
        OutputChangeError::Paused
        | OutputChangeError::Mirror { .. }
        | OutputChangeError::MirrorPower { .. }
        | OutputChangeError::Rules { .. }
        | OutputChangeError::Refused(_)
        | OutputChangeError::StepsRefused(_) => ErrorCode::Refused,
    };
    Response::error(code, error.to_string())
}

/// `ime restart` and `policy restart`: restarts `svc`, or says that kokeWM runs none
/// (`missing`), or why its start check refused the start (another fcitx5 owns the bus name).
fn restart(target: &mut impl IpcTarget, svc: ServiceId, missing: &str) -> Response {
    match target.restart_service(svc) {
        Ok(()) => {
            tracing::info!(service = ?svc, "a restart was asked for over IPC");
            Response::ok(&())
        }
        Err(RestartError::Supervisor(SupervisorError::Unknown(_))) => {
            Response::error(ErrorCode::NotFound, missing)
        }
        Err(RestartError::Refused(why)) => Response::error(ErrorCode::Refused, why),
        Err(e) => Response::error(ErrorCode::Failed, e.to_string()),
    }
}

/// `policy message`: sends it to the policy process, or says why it was not sent.
fn policy_message(state: &mut State, name: String, body: String) -> Response {
    let Err(error) = state.send_policy_message(name, body) else {
        return Response::ok(&());
    };
    let code = match &error {
        NotSent::Invalid(_) => ErrorCode::BadRequest,
        NotSent::OldHost(_) => ErrorCode::Unsupported,
        NotSent::NoHost(_) | NotSent::TooMany => ErrorCode::Refused,
    };
    Response::error(code, error.to_string())
}

/// `config reload`: reads the configuration again, as a save of its file does. When it
/// cannot be used, the current one stays and the error says why: there is no directory
/// (`unsupported`), no file (`not_found`), a file kokeWM cannot read (`failed`) or one it
/// refuses (`refused`, with every problem).
fn reload_config(state: &mut State) -> Response {
    let Err(error) = state.reload_config() else {
        return Response::ok(&());
    };
    let code = match &error {
        ReloadError::NoDirectory => ErrorCode::Unsupported,
        ReloadError::Missing(_) => ErrorCode::NotFound,
        ReloadError::Load(LoadError::Read { .. }) => ErrorCode::Failed,
        ReloadError::Load(LoadError::Invalid { .. }) => ErrorCode::Refused,
    };
    Response::error(code, format!("{error}; the current configuration stays"))
}

fn census(snapshot: &CensusSnapshot) -> reply::Census {
    reply::Census {
        kinds: snapshot
            .iter()
            .map(|(key, tally)| reply::CensusKind {
                name: key.name().into(),
                count: tally.count,
                bytes: tally.bytes,
            })
            .collect(),
    }
}

/// The outputs of `target`'s state, with the color its backend shows on each.
fn outputs(target: &mut impl IpcTarget) -> reply::Outputs {
    let heads: Vec<HeadId> = target
        .state_mut()
        .outputs
        .iter()
        .map(|(_, entry)| entry.head)
        .collect();
    let colors: Vec<DesiredColor> = heads.iter().map(|&h| target.output_color(h)).collect();
    let mirrors = target.mirrors().into_iter().map(mirror).collect();
    let outputs: &Outputs = &target.state_mut().outputs;
    reply::Outputs {
        outputs: outputs
            .iter()
            .zip(colors)
            .map(|((_, entry), color)| output(entry, color))
            .collect(),
        mirrors,
    }
}

fn mirror(shown: ShownMirror) -> reply::Mirror {
    let identity = shown.identity;
    reply::Mirror {
        name: identity.connector,
        make: identity.make,
        model: identity.model,
        serial: identity.serial,
        mode: reply::Mode {
            width: shown.mode.size.w(),
            height: shown.mode.size.h(),
            refresh_mhz: Some(shown.mode.refresh_mhz).filter(|&mhz| mhz > 0),
        },
        transform: transform_name(shown.transform).into(),
        hdr: matches!(shown.color, DesiredColor::Hdr(_)),
        source: shown.source,
    }
}

fn output(entry: &OutputEntry, color: DesiredColor) -> reply::Output {
    let (hdr, sdr_white) = match color {
        DesiredColor::Sdr | DesiredColor::Sdr10 => (false, None),
        DesiredColor::Hdr(overrides) => (
            true,
            Some(
                overrides
                    .reference_white
                    .map_or(DEFAULT_REFERENCE_WHITE, Nits::get),
            ),
        ),
    };
    let frame = entry.frame;
    let mode = frame.mode_size();
    let logical = frame.logical_rect();
    let identity = &entry.identity;
    reply::Output {
        name: identity.connector.clone(),
        make: identity.make.clone(),
        model: identity.model.clone(),
        serial: identity.serial.clone(),
        mode: reply::Mode {
            width: mode.w(),
            height: mode.h(),
            refresh_mhz: entry
                .output
                .current_mode()
                .and_then(|m| u32::try_from(m.refresh).ok())
                .filter(|&mhz| mhz > 0),
        },
        scale: frame.scale().as_f64(),
        transform: transform_name(frame.transform()).into(),
        x: logical.left(),
        y: logical.top(),
        width: logical.width(),
        height: logical.height(),
        hdr,
        sdr_white,
        is_virtual: entry.is_virtual,
    }
}

/// The documented name of `transform` (`reply::Output::transform`).
pub(super) fn transform_name(transform: Transform) -> &'static str {
    match transform {
        Transform::Normal => "normal",
        Transform::_90 => "90",
        Transform::_180 => "180",
        Transform::_270 => "270",
        Transform::Flipped => "flipped",
        Transform::Flipped90 => "flipped-90",
        Transform::Flipped180 => "flipped-180",
        Transform::Flipped270 => "flipped-270",
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use koke_color::Nits;
    use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
    use koke_ipc::reply::{self, Census, CensusKind, Mode, Output, Outputs, Version};
    use koke_ipc::{ErrorCode, OutputSelector, PROTOCOL_VERSION, Request, Response, Value};

    use super::{IpcTarget, answer};
    use crate::app::State;
    use crate::app::control::ControlError;
    use crate::app::deferred::AppData;
    use crate::app::output_change::{
        MirrorChange, OutputChange, OutputChangeError, OutputSet, PowerChange, RefusedOutputStep,
        ShownMirror, TestedOutputs,
    };
    use crate::app::output_config::{ConfigureOutputsError, Step};
    use crate::app::profiles::file::ProfilesError;
    use crate::app::profiles::{MirrorProblem, OutputSettings};
    use crate::app::services::RestartError;
    use crate::app::supervisor::{ServiceId, SupervisorError};
    use crate::app::vrr::{VrrReason, VrrReport};
    use crate::config::{CONFIG_FILE, ModContext};
    use crate::output::configure::{
        ColorOverrides, ConfigureError, DesiredColor, HeadId, PlanError, Power,
    };
    use crate::output::vrr::VrrMode;
    use crate::testkit::fake_policy::FakePolicy;
    use crate::testkit::fixture::Fixture;

    /// A loop data around a fixture's state: it records what the requests that act ask of
    /// it and does it, or refuses it with `refusal` (once); of the services, it runs those
    /// of `services`.
    struct Target {
        fixture: Fixture,
        changes: Vec<OutputChange>,
        powers: Vec<PowerChange>,
        mirrorings: Vec<MirrorChange>,
        /// What `mirrors` hands out.
        mirrors: Vec<ShownMirror>,
        restarts: Vec<ServiceId>,
        services: Vec<ServiceId>,
        refusal: Option<OutputChangeError>,
        /// Why the next restart's start check refuses, if it does (once).
        restart_refusal: Option<String>,
        /// What each head shows, where not SDR.
        colors: Vec<(HeadId, DesiredColor)>,
        /// `--debug-allow-gpu-lost`, and how many losses were injected.
        allow_gpu_lost: bool,
        gpu_lost_injections: usize,
        /// What `recent_frames` hands out.
        recent: Vec<(
            crate::input::OutputId,
            Vec<crate::app::frame_times::RecentFrame>,
        )>,
        /// The VRR of each head that has one (a TTY's).
        vrr: Vec<(HeadId, VrrReport)>,
        /// The changes of each `output test`, and its answer (a backend that drives no KMS
        /// device's without one).
        tests: Vec<Vec<OutputChange>>,
        tested: Option<Result<TestedOutputs, OutputChangeError>>,
        unchecked: Vec<smithay::backend::allocator::Format>,
        /// What `blur_status` hands out.
        blur: Vec<(crate::input::OutputId, super::BlurStatus)>,
        /// What `frame_counts` hands out.
        counts: Vec<(
            crate::input::OutputId,
            crate::app::frame_counts::FrameCounts,
        )>,
        /// What `input_devices` hands out.
        devices: Vec<crate::app::input::report::DeviceReport>,
    }

    impl Target {
        fn new(fixture: Fixture) -> Self {
            Self {
                fixture,
                changes: Vec::new(),
                powers: Vec::new(),
                mirrorings: Vec::new(),
                mirrors: Vec::new(),
                restarts: Vec::new(),
                services: Vec::new(),
                refusal: None,
                restart_refusal: None,
                colors: Vec::new(),
                allow_gpu_lost: false,
                gpu_lost_injections: 0,
                recent: Vec::new(),
                vrr: Vec::new(),
                tests: Vec::new(),
                tested: None,
                unchecked: Vec::new(),
                blur: Vec::new(),
                counts: Vec::new(),
                devices: Vec::new(),
            }
        }

        fn with_one_output() -> Self {
            Self::new(Fixture::new().unwrap())
        }

        fn answer(&mut self, request: Request) -> Response {
            answer(self, request)
        }
    }

    impl AppData for Target {
        fn state_mut(&mut self) -> &mut State {
            self.fixture.state_mut()
        }
    }

    impl IpcTarget for Target {
        fn input_devices(&self, most: usize) -> crate::app::input::report::DeviceReports {
            crate::app::input::report::DeviceReports {
                first: self.devices.iter().take(most).cloned().collect(),
                more: self.devices.len().saturating_sub(most),
            }
        }

        fn change_output(&mut self, change: &OutputChange) -> Result<(), OutputChangeError> {
            self.changes.push(change.clone());
            self.refusal.take().map_or(Ok(()), Err)
        }

        fn power_outputs(&mut self, change: &PowerChange) -> Result<(), OutputChangeError> {
            self.powers.push(change.clone());
            self.refusal.take().map_or(Ok(()), Err)
        }

        fn mirror_output(&mut self, change: &MirrorChange) -> Result<(), OutputChangeError> {
            self.mirrorings.push(change.clone());
            self.refusal.take().map_or(Ok(()), Err)
        }

        fn mirrors(&self) -> Vec<ShownMirror> {
            self.mirrors.clone()
        }

        fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
            if !self.services.contains(&svc) {
                return Err(SupervisorError::Unknown(svc).into());
            }
            self.restarts.push(svc);
            self.restart_refusal
                .take()
                .map_or(Ok(()), |why| Err(RestartError::Refused(why)))
        }

        fn output_color(&self, head: HeadId) -> DesiredColor {
            self.colors
                .iter()
                .find(|(h, _)| *h == head)
                .map_or(DesiredColor::Sdr, |&(_, color)| color)
        }

        fn allow_gpu_lost(&self) -> bool {
            self.allow_gpu_lost
        }

        fn inject_gpu_lost(&mut self) {
            self.gpu_lost_injections += 1;
        }

        fn recent_frames(
            &mut self,
        ) -> Vec<(
            crate::input::OutputId,
            Vec<crate::app::frame_times::RecentFrame>,
        )> {
            self.recent.clone()
        }

        fn vrr_status(&self, head: HeadId) -> Option<VrrReport> {
            self.vrr
                .iter()
                .find(|(h, _)| *h == head)
                .map(|(_, report)| report.clone())
        }

        fn test_outputs(
            &mut self,
            changes: &[OutputChange],
        ) -> Result<TestedOutputs, OutputChangeError> {
            self.tests.push(changes.to_vec());
            self.tested
                .take()
                .unwrap_or(Err(OutputChangeError::Unsupported))
        }

        fn unchecked_client_formats(&self) -> Vec<smithay::backend::allocator::Format> {
            self.unchecked.clone()
        }

        fn blur_status(&mut self) -> Vec<(crate::input::OutputId, super::BlurStatus)> {
            self.blur.clone()
        }

        fn frame_counts(
            &self,
        ) -> Vec<(
            crate::input::OutputId,
            crate::app::frame_counts::FrameCounts,
        )> {
            self.counts.clone()
        }
    }

    /// ADR-041: the change reaches the backend whole; what cannot be mirrored, and the power of
    /// a mirror alone, are refused with the reason.
    #[test]
    fn output_mirror_changes_what_the_output_mirrors_or_says_why_not() {
        let mut target = Target::with_one_output();
        let ask = |source: Option<&str>| Request::OutputMirror {
            output: "DP-4".into(),
            source: source.map(Into::into),
            save: source.is_some(),
        };

        assert_eq!(ok(target.answer(ask(Some("DP-2")))), Value::Null);
        assert_eq!(ok(target.answer(ask(None))), Value::Null);
        let change = |source: Option<&str>| MirrorChange {
            output: "DP-4".into(),
            source: source.map(Into::into),
            save: source.is_some(),
        };
        assert_eq!(target.mirrorings, [change(Some("DP-2")), change(None)]);

        target.refusal = Some(OutputChangeError::Mirror {
            output: "DP-4".into(),
            problem: MirrorProblem::Cycle("DP-2".into()),
        });
        let (code, message) = error(target.answer(ask(Some("DP-2"))));
        assert_eq!(code, ErrorCode::Refused);
        assert_eq!(
            message,
            "DP-4: DP-2 mirrors this output, and two outputs cannot mirror each other"
        );

        target.refusal = Some(OutputChangeError::MirrorPower {
            output: "DP-4".into(),
            mirrored: "DP-2".into(),
        });
        let (code, message) = error(target.answer(Request::OutputPower {
            output: OutputSelector::Named("DP-4".into()),
            on: false,
        }));
        assert_eq!(code, ErrorCode::Refused);
        assert_eq!(message, "DP-4 mirrors DP-2, whose power it follows");
    }

    /// The mirrors are listed apart from the outputs of the desktop, with what they mirror.
    #[test]
    fn outputs_lists_the_mirrors_apart() {
        let mut target = Target::with_one_output();
        let mirror = ShownMirror {
            identity: crate::output::configure::HeadIdentity {
                make: "IOC".into(),
                model: "27M2V".into(),
                serial: "S4".into(),
                connector: "DP-4".into(),
            },
            mode: crate::output::configure::Mode {
                size: Size::new(1920, 1080).unwrap(),
                refresh_mhz: 60_000,
            },
            transform: Transform::_90,
            color: DesiredColor::Hdr(ColorOverrides::default()),
            source: Some("DP-2".into()),
        };
        let black = ShownMirror {
            color: DesiredColor::Sdr,
            source: None,
            ..mirror.clone()
        };
        target.mirrors = vec![mirror, black];

        let outputs: Outputs = reply::decode(ok(target.answer(Request::Outputs))).unwrap();

        assert_eq!(outputs.outputs.len(), 1);
        let [first, second] = &outputs.mirrors[..] else {
            panic!("two mirrors, not {:?}", outputs.mirrors);
        };
        assert_eq!(
            (first.name.as_str(), first.model.as_str()),
            ("DP-4", "27M2V")
        );
        assert_eq!((first.mode.width, first.mode.height), (1920, 1080));
        assert_eq!(first.transform, "90");
        assert!(first.hdr && !second.hdr);
        assert_eq!(first.source.as_deref(), Some("DP-2"));
        assert_eq!(second.source, None);
    }

    /// m5a-plan X2 "`kokectl output test` の答え": the changes reach the backend as changes
    /// of the outputs' settings (never saved); a configuration that passes is answered with
    /// each output it lights, one the TEST or the rules refuse with `refused`, one that
    /// cannot be TESTed with `failed`, and a backend that drives no KMS device refuses it
    /// with `unsupported`.
    #[test]
    fn output_test_answers_what_the_backends_test_says() {
        use crate::app::output_change::TestedOutput;
        use crate::app::profiles::ModeSpec;
        use crate::output::configure::Mode as HeadMode;
        use smithay::backend::allocator::{Format, Fourcc, Modifier};

        let mut target = Target::with_one_output();
        let ask = Request::OutputTest {
            changes: vec![
                koke_ipc::OutputTestChange {
                    output: "DP-2".into(),
                    enabled: None,
                    mode: Some(Mode {
                        width: 3840,
                        height: 2160,
                        refresh_mhz: Some(144_000),
                    }),
                    hdr: Some(true),
                },
                koke_ipc::OutputTestChange {
                    output: "DP-4".into(),
                    enabled: Some(false),
                    mode: None,
                    hdr: None,
                },
            ],
        };
        target.tested = Some(Ok(TestedOutputs {
            outputs: vec![TestedOutput {
                output: "DP-2".into(),
                mode: HeadMode {
                    size: Size::new(3840, 2160).unwrap(),
                    refresh_mhz: 143_998,
                },
                hdr: true,
                format: Format {
                    code: Fourcc::Xrgb2101010,
                    modifier: Modifier::Linear,
                },
            }],
        }));

        let passed: reply::TestedOutputs = reply::decode(ok(target.answer(ask.clone()))).unwrap();
        target.tested = Some(Err(OutputChangeError::Refused(
            ConfigureOutputsError::Modes(ControlError::Configure(ConfigureError::TestRefused {
                reason: "KMS refused the configuration (EINVAL)".into(),
            })),
        )));
        let refused = target.answer(ask.clone());
        target.tested = Some(Err(OutputChangeError::Untested("unread".into())));
        let untested = target.answer(ask.clone());
        let unsupported = target.answer(Request::OutputTest { changes: vec![] });

        assert_eq!(
            passed.outputs,
            [reply::TestedOutput {
                name: "DP-2".into(),
                mode: Mode {
                    width: 3840,
                    height: 2160,
                    refresh_mhz: Some(143_998),
                },
                hdr: true,
                format: "XR30".into(),
                modifier: 0,
            }]
        );
        let (refused, why) = error(refused);
        assert_eq!(refused, ErrorCode::Refused);
        assert!(why.contains("EINVAL"), "{why}");
        assert_eq!(error(untested).0, ErrorCode::Failed);
        assert_eq!(error(unsupported).0, ErrorCode::Unsupported);
        let dp2 = OutputChange {
            output: "DP-2".into(),
            settings: OutputSettings {
                mode: Some(ModeSpec {
                    width: 3840,
                    height: 2160,
                    refresh_mhz: Some(144_000),
                }),
                hdr: Some(true),
                ..OutputSettings::default()
            },
            save: false,
        };
        let dp4 = OutputChange {
            output: "DP-4".into(),
            settings: OutputSettings {
                enabled: Some(false),
                ..OutputSettings::default()
            },
            save: false,
        };
        assert_eq!(target.tests[0], [dp2, dp4]);
        assert!(target.tests[3].is_empty());
    }

    /// Z3: `debug frames` names each output's latest frames by its connector, in the order
    /// of the outputs table, with their ids (m5a-plan 3 の 25) and their GPU pass times
    /// (pending and unknown ones as such, none for a frame the GPU did no work for), and the
    /// captures submitted without a frame by their point alone.
    #[test]
    fn debug_frames_are_each_outputs_latest_frames_by_name() {
        use std::time::Duration;

        use koke_render::{FrameTimes, PassTimes};
        use koke_resource::retire::GpuPoint;
        use koke_time::MonoTime;

        use crate::app::frame_times::{GpuTimes, RecentFrame};
        use crate::output::FrameId;

        let mut target = Target::new(Fixture::two_outputs().unwrap());
        let ids = target.fixture.output_ids();
        let names: Vec<String> = ids
            .iter()
            .map(|&id| {
                let outputs = &target.state_mut().outputs;
                outputs.get(id).unwrap().identity.connector.clone()
            })
            .collect();
        let frame = |point: u64, times| RecentFrame {
            frame: Some(FrameId(point)),
            t_render: MonoTime::from_since_origin(Duration::from_nanos(point * 10)),
            timing: None,
            gpu: Some(GpuTimes {
                point: GpuPoint::new(point),
                times,
            }),
            start: None,
        };
        let without_gpu_work = RecentFrame {
            frame: Some(FrameId(9)),
            t_render: MonoTime::from_since_origin(Duration::from_nanos(90)),
            timing: None,
            gpu: None,
            start: None,
        };
        let captures = RecentFrame {
            frame: None,
            ..frame(6, FrameTimes::Pending)
        };
        let measured = FrameTimes::Measured(PassTimes {
            upload: Duration::from_nanos(1),
            scene: Duration::from_nanos(2),
            backdrop: Duration::from_nanos(3),
            encode: Duration::from_nanos(4),
            capture: Duration::from_nanos(5),
            layer: Some(Duration::from_nanos(6)),
            ..PassTimes::default()
        });
        // Handed out in the other order: the reply follows the outputs table.
        target.recent = vec![
            (
                ids[1],
                vec![without_gpu_work, frame(5, FrameTimes::Pending), captures],
            ),
            (
                ids[0],
                vec![frame(3, measured), frame(4, FrameTimes::Unknown)],
            ),
        ];
        let frames: reply::Frames = reply::decode(ok(target.answer(Request::DebugFrames))).unwrap();
        let time = |point: u64, gpu| reply::FrameTime {
            frame: Some(point),
            point: Some(point),
            t_render_ns: point * 10,
            timing: None,
            gpu,
            start: None,
        };
        assert_eq!(
            frames,
            reply::Frames {
                outputs: vec![
                    reply::OutputFrames {
                        name: names[0].clone(),
                        counts: None,
                        frames: vec![
                            time(
                                3,
                                reply::GpuTime::Measured {
                                    upload_ns: 1,
                                    scene_ns: 2,
                                    backdrop_ns: 3,
                                    encode_ns: 4,
                                    capture_ns: 5,
                                    snapshot_ns: None,
                                    layer_ns: Some(6),
                                    mip_gen_ns: None,
                                    post_ns: None,
                                    blur_ns: None,
                                }
                            ),
                            time(4, reply::GpuTime::Unknown),
                        ],
                    },
                    reply::OutputFrames {
                        name: names[1].clone(),
                        counts: None,
                        frames: vec![
                            reply::FrameTime {
                                frame: Some(9),
                                point: None,
                                t_render_ns: 90,
                                timing: None,
                                gpu: reply::GpuTime::NoWork,
                                start: None,
                            },
                            time(5, reply::GpuTime::Pending),
                            reply::FrameTime {
                                frame: None,
                                ..time(6, reply::GpuTime::Pending)
                            },
                        ],
                    },
                ],
                reverted: vec![],
            }
        );
        // A backend without frames answers with no outputs.
        target.recent.clear();
        let frames: reply::Frames = reply::decode(ok(target.answer(Request::DebugFrames))).unwrap();
        assert_eq!(frames.outputs, []);
    }

    /// Judgment-log 146.3: `debug frames` gives each output the counts its backend keeps (by
    /// its connector name, with its number in the run) and the `wl_output`s its clients hold
    /// now; an output its backend keeps no counts of has none.
    #[test]
    fn debug_frames_tell_each_outputs_counts() {
        use crate::app::frame_counts::{Attempt, FrameCounts, IterationAsks};
        use crate::app::redraw::DamageCause::{Commit, Cursor};
        use crate::app::redraw::DamageCauses;

        let mut target = Target::new(Fixture::two_outputs().unwrap());
        let ids = target.fixture.output_ids();
        let mut client = target.fixture.connect().unwrap();
        client.bind_output_again(0).unwrap();
        target.fixture.roundtrip(&mut client).unwrap();
        target.recent = vec![(ids[0], Vec::new()), (ids[1], Vec::new())];
        let mut counts = FrameCounts::default();
        counts.asked(IterationAsks {
            damage: DamageCauses::from([Commit, Cursor]),
            animating: true,
            callbacks: false,
        });
        counts.asked(IterationAsks::default());
        for attempt in [Attempt::Submitted, Attempt::Skipped, Attempt::Skipped] {
            counts.attempted(attempt);
        }
        target.counts = vec![(ids[0], counts)];

        let frames: reply::Frames = reply::decode(ok(target.answer(Request::DebugFrames))).unwrap();
        let told: Vec<Option<reply::OutputCounts>> =
            frames.outputs.iter().map(|o| o.counts).collect();
        assert_eq!(
            told,
            [
                Some(reply::OutputCounts {
                    output_id: ids[0].0,
                    iterations: 2,
                    asks: reply::Asks {
                        damaged: 1,
                        commit: 1,
                        cursor: 1,
                        animating: 1,
                        ..reply::Asks::default()
                    },
                    attempts: reply::Attempts {
                        submitted: 1,
                        skipped: 2,
                        ..reply::Attempts::default()
                    },
                    wl_outputs: 2,
                }),
                None,
            ]
        );
        drop(client);
    }

    /// Judgment-log 133: `debug frames` tells a measured frame's blur passes (koke-render's
    /// `PassTimes::blur`) as `blur_ns`, and none for a frame that blurred no glass (it drew
    /// the blurs its glasses kept, or it has none).
    #[test]
    fn debug_frames_tell_each_frames_blur_passes() {
        use std::time::Duration;

        use koke_render::{FrameTimes, PassTimes};
        use koke_resource::retire::GpuPoint;
        use koke_time::MonoTime;

        use crate::app::frame_times::{GpuTimes, RecentFrame};
        use crate::output::FrameId;

        let frame = |point: u64, blur: Option<u64>| RecentFrame {
            frame: Some(FrameId(point)),
            t_render: MonoTime::from_since_origin(Duration::from_nanos(point * 10)),
            timing: None,
            gpu: Some(GpuTimes {
                point: GpuPoint::new(point),
                times: FrameTimes::Measured(PassTimes {
                    scene: Duration::from_nanos(2),
                    blur: blur.map(Duration::from_nanos),
                    ..PassTimes::default()
                }),
            }),
            start: None,
        };
        let mut target = Target::with_one_output();
        let id = target.fixture.output_id();
        target.recent = vec![(id, vec![frame(3, Some(700_000)), frame(4, None)])];
        let frames: reply::Frames = reply::decode(ok(target.answer(Request::DebugFrames))).unwrap();
        let blurs: Vec<Option<u64>> = frames.outputs[0]
            .frames
            .iter()
            .map(|f| match f.gpu {
                reply::GpuTime::Measured {
                    scene_ns, blur_ns, ..
                } => {
                    assert_eq!(scene_ns, 2, "{f:?}");
                    blur_ns
                }
                other => panic!("a measured frame: {other:?}"),
            })
            .collect();
        assert_eq!(blurs, [Some(700_000), None]);
    }

    /// m5a-plan T2 (4.7's visibility): `debug frames` tells how each frame's start was
    /// planned: its target, class and estimate, `planned` and the offset or the reason it
    /// started at once, an overload, and a late timer or an early draw.
    #[test]
    fn debug_frames_tell_each_frames_start() {
        use std::time::Duration;

        use koke_time::MonoTime;
        use koke_timing::{CostClass, Early, Generation, Grid, NowReason, Planned, Start};

        use crate::app::frame_times::RecentFrame;
        use crate::app::render_starts::{FrameStart, Replanned};
        use crate::app::stats::StartRecord;
        use crate::output::FrameId;

        let at = |ns: u64| MonoTime::from_since_origin(Duration::from_nanos(ns));
        let record = |start, estimate: Option<u64>| StartRecord {
            planned: Planned {
                target: at(7000),
                start,
                overload: false,
                generation: Generation::default(),
            },
            decided: at(1000),
            class: CostClass::Composite,
            estimate: estimate.map(Duration::from_nanos),
            grid: Grid::Fixed {
                shown: None,
                refresh: Duration::from_nanos(6944),
            },
        };
        let frame = |id: u64, start| RecentFrame {
            frame: Some(FrameId(id)),
            t_render: at(id),
            timing: None,
            gpu: None,
            start: Some(start),
        };
        let mut target = Target::with_one_output();
        let id = target.fixture.output_id();
        target.recent = vec![(
            id,
            vec![
                frame(
                    1,
                    FrameStart {
                        record: record(Start::At(at(1500)), Some(3000)),
                        replan: Some(Replanned::Late(Duration::from_nanos(800))),
                        started: at(2300),
                    },
                ),
                frame(
                    2,
                    FrameStart {
                        record: record(Start::Now(NowReason::Cold), None),
                        replan: None,
                        started: at(1000),
                    },
                ),
                frame(
                    3,
                    FrameStart {
                        record: record(Start::At(at(2000)), Some(3000)),
                        replan: Some(Replanned::Early(Early::CaptureStarted)),
                        started: at(1200),
                    },
                ),
            ],
        )];
        let frames: reply::Frames = reply::decode(ok(target.answer(Request::DebugFrames))).unwrap();
        let starts: Vec<reply::FrameStart> = frames.outputs[0]
            .frames
            .iter()
            .map(|f| f.start.clone().expect("a start"))
            .collect();
        let start = |reason: &str, offset_ns, estimate_ns, replan: Option<&str>, late_ns| {
            reply::FrameStart {
                target_ns: 7000,
                class: "composite".into(),
                estimate_ns,
                reason: reason.into(),
                offset_ns,
                overload: false,
                replan: replan.map(str::to_owned),
                late_ns,
            }
        };
        assert_eq!(
            starts,
            [
                start("planned", Some(500), Some(3000), Some("late"), Some(800)),
                start("cold", None, None, None, None),
                start(
                    "planned",
                    Some(1000),
                    Some(3000),
                    Some("early:capture-started"),
                    None
                ),
            ]
        );
    }

    /// m5a-plan T2: `debug scheduler predictive on|off` switches the predictive start and
    /// answers with it.
    #[test]
    fn debug_scheduler_predictive_switches_the_prediction() {
        let mut target = Target::with_one_output();
        assert!(target.state_mut().predictive());
        let off: reply::Scheduler = reply::decode(ok(
            target.answer(Request::DebugSchedulerPredictive { on: false })
        ))
        .unwrap();
        assert_eq!(off, reply::Scheduler { predictive: false });
        assert!(!target.state_mut().predictive());
        let on: reply::Scheduler = reply::decode(ok(
            target.answer(Request::DebugSchedulerPredictive { on: true })
        ))
        .unwrap();
        assert!(on.predictive && target.state_mut().predictive());
    }

    /// G7, G8: `effects status` shows the trial markers and every heavy effect;
    /// `effects reset` takes an effect out of its quarantine and answers with the status
    /// after it; a name that is no heavy effect's is `not_found`.
    #[test]
    fn effects_status_and_reset() {
        use crate::app::effects::Effect;
        use crate::app::trial::{BuildId, BuiltinEffect, TrialPlace, Trials};

        let mut target = Target::with_one_output();
        let off: reply::Effects = reply::decode(ok(target.answer(Request::EffectsStatus))).unwrap();
        assert_eq!(off.markers, "off");
        assert_eq!(off.markers_off, "the session has no state directory");
        assert_eq!(off.effects.len(), Effect::ALL.len());
        assert!(off.effects.iter().all(|e| e.trial == "untried"), "{off:?}");

        let dir = tempfile::tempdir().unwrap();
        target.state_mut().start_effects(Trials::open(TrialPlace {
            state: Some(dir.path()),
            bypass: false,
            build: BuildId::of("b1", || Err(std::io::ErrorKind::NotFound.into())),
        }));
        assert!(
            target
                .state_mut()
                .effects_mut()
                .admit(Effect::Zap, koke_time::MonoTime::ORIGIN)
        );
        assert!(
            target
                .state_mut()
                .effects_mut()
                .admit(Effect::Expo, koke_time::MonoTime::ORIGIN)
        );
        target.state_mut().effects_mut().device_lost();
        let lost: reply::Effects =
            reply::decode(ok(target.answer(Request::EffectsStatus))).unwrap();
        assert_eq!((lost.markers.as_str(), lost.build.as_str()), ("on", "b1"));
        let trial = |status: &reply::Effects, name: &str| {
            status
                .effects
                .iter()
                .find(|e| e.name == name)
                .map(|e| e.trial.clone())
                .unwrap()
        };
        assert_eq!(trial(&lost, "zap"), "quarantined");
        assert_eq!(trial(&lost, "expo"), "quarantined");

        let reset: reply::Effects = reply::decode(ok(target.answer(Request::EffectsReset {
            effect: Some("zap".into()),
        })))
        .unwrap();
        assert_eq!(trial(&reset, "zap"), "untried");
        assert_eq!(trial(&reset, "expo"), "quarantined");
        let all: reply::Effects =
            reply::decode(ok(target.answer(Request::EffectsReset { effect: None }))).unwrap();
        assert_eq!(trial(&all, "expo"), "untried");

        assert!(matches!(
            target.answer(Request::EffectsReset {
                effect: Some("blur".into())
            }),
            Response::Error {
                code: ErrorCode::NotFound,
                ..
            }
        ));
    }

    /// G5 (m7-plan 4.7): `effects status` tells the user shaders the trial records quarantined
    /// with this build, settled from a marker left behind at the start (before any
    /// declaration); `effects reset` with no name takes them out, and a session without them
    /// tells none.
    #[test]
    fn effects_status_and_reset_tell_the_quarantined_user_shaders() {
        use crate::app::trial::{BuildId, TrialPlace, Trials};

        let mut target = Target::with_one_output();
        let none: reply::Effects =
            reply::decode(ok(target.answer(Request::EffectsStatus))).unwrap();
        assert_eq!(none.shaders, vec![]);

        let dir = tempfile::tempdir().unwrap();
        let key = "5a".repeat(32);
        let trial = dir.path().join("trial");
        std::fs::create_dir_all(&trial).unwrap();
        std::fs::write(
            trial.join(format!("user-{key}")),
            format!(
                "kokewm trial marker 1\nbuild=b1\neffect=user-{key}\ngeneration=1\npid=1\n\
                 started=0\n"
            ),
        )
        .unwrap();
        target.state_mut().start_effects(Trials::open(TrialPlace {
            state: Some(dir.path()),
            bypass: false,
            build: BuildId::of("b1", || Err(std::io::ErrorKind::NotFound.into())),
        }));
        let status: reply::Effects =
            reply::decode(ok(target.answer(Request::EffectsStatus))).unwrap();
        assert_eq!(
            status.shaders,
            [reply::ShaderState {
                key,
                state: "quarantined".into(),
                reason: None,
                trial: "quarantined".into(),
                reverted: None,
                pipeline: None,
            }]
        );
        let reset: reply::Effects =
            reply::decode(ok(target.answer(Request::EffectsReset { effect: None }))).unwrap();
        assert_eq!(reset.shaders, vec![]);
    }

    /// AU-2 (m7-plan 4.8): `effects status` tells where the effects come from (none declared
    /// and no copy: the emergency path; the default package declared: the policy's) and
    /// kokeWM's declared copy once the session keeps one.
    #[test]
    fn effects_status_tells_where_the_effects_come_from_and_the_copy() {
        let mut target = Target::with_one_output();
        let status = |target: &mut Target| -> reply::Effects {
            reply::decode(ok(target.answer(Request::EffectsStatus))).unwrap()
        };
        let first = status(&mut target);
        assert_eq!((first.source.as_str(), first.copy), ("emergency", None));
        let dir = tempfile::tempdir().unwrap();
        target.state_mut().start_declared_copy(dir.path());
        let kept = status(&mut target);
        let copy = kept.copy.expect("the copy");
        assert!(
            !copy.disabled && copy.writes == 0 && copy.failed == 0,
            "{copy:?}"
        );
        target.state_mut().hold_the_default_package();
        assert_eq!(status(&mut target).source, "declared");
    }

    /// m6-plan 4.3a "ぼかしの落とし" (I3): `effects status` and `effects reset` tell each
    /// output's blur as the loop data hands it, by its connector name in the order of the
    /// outputs table; a fallback with its cooling left.
    #[test]
    fn effects_status_tells_each_outputs_blur() {
        use std::time::Duration;

        use koke_render::GlassStats;

        use crate::app::effects::{BlurState, FallbackReason};

        let mut target = Target::new(Fixture::two_outputs().unwrap());
        let none: reply::Effects =
            reply::decode(ok(target.answer(Request::EffectsStatus))).unwrap();
        assert_eq!(none.blur, []);

        let ids = target.fixture.output_ids();
        let names: Vec<String> = ids
            .iter()
            .map(|&id| {
                let outputs = &target.state_mut().outputs;
                outputs.get(id).unwrap().identity.connector.clone()
            })
            .collect();
        let now = koke_time::Clock::now(&target.state_mut().clock);
        let glass = GlassStats {
            runs: 3,
            reuses: 40,
            batches: 2,
            kept: 0,
        };
        // Handed out in the other order: the reply follows the outputs table.
        target.blur = vec![
            (
                ids[1],
                super::BlurStatus {
                    state: BlurState::Fallback {
                        until: now.checked_add(Duration::from_secs(5)).unwrap(),
                        reason: FallbackReason::Overrun,
                    },
                    cooling: Duration::from_secs(20),
                    glass,
                    past_area: crate::app::effects::PastAreaCounts::default(),
                    mapped: crate::app::effects::MappedCounts::default(),
                },
            ),
            (
                ids[0],
                super::BlurStatus {
                    state: BlurState::Enabled,
                    cooling: Duration::from_secs(10),
                    glass: GlassStats::default(),
                    past_area: crate::app::effects::PastAreaCounts::default(),
                    mapped: crate::app::effects::MappedCounts::default(),
                },
            ),
        ];
        for request in [
            Request::EffectsStatus,
            Request::EffectsReset { effect: None },
        ] {
            let told: reply::Effects = reply::decode(ok(target.answer(request))).unwrap();
            assert_eq!(
                told.blur,
                [
                    reply::OutputBlur {
                        output: names[0].clone(),
                        state: "enabled".into(),
                        reason: None,
                        cooling_left_ms: None,
                        next_cooling_ms: 10_000,
                        blurs: 0,
                        reuses: 0,
                        batches: 0,
                        past_area: 0,
                        past_area_total: 0,
                        past_area_kept: 0,
                        mapped: 0,
                        mapped_total: 0,
                    },
                    reply::OutputBlur {
                        output: names[1].clone(),
                        state: "fallback".into(),
                        reason: Some("overrun".into()),
                        cooling_left_ms: told.blur[1].cooling_left_ms,
                        next_cooling_ms: 20_000,
                        blurs: 3,
                        reuses: 40,
                        batches: 2,
                        past_area: 0,
                        past_area_total: 0,
                        past_area_kept: 0,
                        mapped: 0,
                        mapped_total: 0,
                    },
                ]
            );
            let left = told.blur[1].cooling_left_ms.expect("a cooling left");
            assert!((1..=5_000).contains(&left), "{left}");
        }
    }

    /// C4: `debug capture` lists the capture sessions now: what each captures (an output by
    /// its connector name, a toplevel by the toplevel list's identifier), its sink, its
    /// client's pid and executable (never a title), how it shows the cursor, its size and
    /// counts; a session that went is no longer listed.
    #[test]
    fn debug_capture_lists_the_sessions_and_never_a_title() {
        use crate::testkit::client::ShmContents;

        let mut target = Target::with_one_output();
        let none: reply::Captures =
            reply::decode(ok(target.answer(Request::DebugCapture))).unwrap();
        assert_eq!(none.sessions, []);

        let fixture = &mut target.fixture;
        let mut app = fixture.connect().unwrap();
        fixture
            .map_toplevel_with(&mut app, ShmContents::Zero, |client, toplevel| {
                client.set_title(toplevel, "a secret title")
            })
            .unwrap();
        let mut grim = fixture.connect().unwrap();
        grim.bind_toplevel_list().unwrap();
        fixture.settle(&mut [&mut app, &mut grim]).unwrap();
        let output = grim.capture_output("fixture-1", true).unwrap();
        let toplevel = grim.capture_foreign_toplevel(0).unwrap();
        fixture.settle(&mut [&mut app, &mut grim]).unwrap();
        let identifier = grim.foreign_toplevels()[0].identifier.clone();

        let payload = ok(target.answer(Request::DebugCapture));
        assert!(!payload.to_string().contains("secret"), "{payload}");
        let listed: reply::Captures = reply::decode(payload).unwrap();
        let pid = Some(std::process::id());
        let exe = std::env::current_exe().unwrap().display().to_string();
        let shown: Vec<_> = listed
            .sessions
            .iter()
            .map(|s| {
                (
                    s.source.as_str(),
                    s.target.as_str(),
                    s.sink.as_str(),
                    s.pid,
                    s.exe.as_str(),
                    s.cursor.as_str(),
                    (s.width, s.height),
                    s.interval_ns,
                    (s.frames, s.missed, s.late, s.hdr_clipped),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "output",
                    "fixture-1",
                    "image-copy",
                    pid,
                    exe.as_str(),
                    "embedded",
                    (1280, 800),
                    None,
                    (0, 0, 0, 0)
                ),
                (
                    "toplevel",
                    identifier.as_str(),
                    "image-copy",
                    pid,
                    exe.as_str(),
                    "hidden",
                    (64, 48),
                    None,
                    (0, 0, 0, 0)
                ),
            ]
        );
        assert_ne!(listed.sessions[0].id, listed.sessions[1].id);

        grim.destroy_capture(output);
        grim.destroy_capture(toplevel);
        target.fixture.settle(&mut [&mut app, &mut grim]).unwrap();
        let gone: reply::Captures =
            reply::decode(ok(target.answer(Request::DebugCapture))).unwrap();
        assert_eq!(gone.sessions, []);
    }

    /// m5b-plan 7.1 s10-mpv (J-3182): `debug surfaces` tells each mapped toplevel's surfaces
    /// by the toplevel list's identifier and app_id, never a title, with their color: an
    /// untagged 8-bit window drawn as it is and eligible to bypass composition, and a window
    /// told PQ on BT.2020 with a mastering display and its MaxCLL, decoded and composited
    /// as color-managed content.
    #[test]
    fn debug_surfaces_tell_each_surfaces_color_and_never_a_title() {
        use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
            Primaries as WirePrimaries, TransferFunction,
        };

        use crate::testkit::client::{ParamsRequest, ShmContents};

        let mut target = Target::with_one_output();
        let none: reply::Surfaces =
            reply::decode(ok(target.answer(Request::DebugSurfaces))).unwrap();
        assert_eq!(none.surfaces, []);

        let fixture = &mut target.fixture;
        let mut app = fixture.connect().unwrap();
        let mapped = ["foot", "mpv"].map(|app_id| {
            fixture
                .map_toplevel_with(&mut app, ShmContents::Zero, |client, toplevel| {
                    client.set_app_id(toplevel, app_id)?;
                    client.set_title(toplevel, "a secret title")
                })
                .unwrap()
        });
        let mpv = mapped[1];
        let manager = app.bind_color_manager(2).unwrap();
        fixture.roundtrip(&mut app).unwrap();
        let surface = app.get_color_surface(manager, mpv).unwrap();
        let creator = app.create_params(manager).unwrap();
        let bt2020 = [
            708_000, 292_000, 170_000, 797_000, 131_000, 46_000, 312_700, 329_000,
        ];
        for request in [
            ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
            ParamsRequest::PrimariesNamed(WirePrimaries::Bt2020.into()),
            ParamsRequest::MasteringPrimaries(bt2020),
            ParamsRequest::MasteringLuminance([50, 1000]),
            ParamsRequest::MaxCll(1000),
        ] {
            app.params(creator, request).unwrap();
        }
        let description = app.create_from_params(creator).unwrap();
        fixture.roundtrip(&mut app).unwrap();
        app.set_surface_description(surface, description, 0)
            .unwrap();
        app.commit(mpv).unwrap();
        fixture.roundtrip(&mut app).unwrap();
        let mut lister = fixture.connect().unwrap();
        lister.bind_toplevel_list().unwrap();
        fixture.settle(&mut [&mut app, &mut lister]).unwrap();
        let ids: Vec<String> = lister
            .foreign_toplevels()
            .iter()
            .map(|t| t.identifier.clone())
            .collect();

        let payload = ok(target.answer(Request::DebugSurfaces));
        assert!(!payload.to_string().contains("secret"), "{payload}");
        let listed: reply::Surfaces = reply::decode(payload).unwrap();
        let shown: Vec<_> = listed
            .surfaces
            .iter()
            .map(|s| {
                (
                    s.toplevel.as_str(),
                    s.app_id.as_str(),
                    s.role.as_str(),
                    s.format.as_deref(),
                    s.modifier,
                    s.description.as_ref().map(|d| d.tf.as_str()),
                    s.decoded,
                    s.scanout.as_str(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    ids[0].as_str(),
                    "foot",
                    "toplevel",
                    Some("AR24"),
                    None,
                    None,
                    false,
                    "eligible"
                ),
                (
                    ids[1].as_str(),
                    "mpv",
                    "toplevel",
                    Some("AR24"),
                    None,
                    Some("st2084_pq"),
                    true,
                    "composited:color-managed"
                ),
            ]
        );
        let told = listed.surfaces[1].description.as_ref().unwrap();
        assert_eq!(told.primaries_named.as_deref(), Some("bt2020"));
        assert_eq!(
            told.mastering_luminance,
            Some(reply::TargetLuminance {
                min: 0.005,
                max: 1000.0
            })
        );
        assert_eq!(
            told.mastering_primaries.map(|p| p.green),
            Some([0.17, 0.797])
        );
        assert_eq!(told.max_cll, Some(1000.0));
        assert_eq!(
            listed.surfaces[0].representation,
            reply::SurfaceRepresentation {
                alpha: "premultiplied_electrical".into(),
                coefficients: None,
                range: None,
                chroma_location: None,
            }
        );
    }

    /// T1: `debug toplevels` names the mapped toplevels by the identifiers the toplevel list
    /// tells (`grim -T` takes them), with their app_ids and never their titles, in the order
    /// they mapped; `--focused` names the focused one alone, and is `not_found` without one.
    #[test]
    fn debug_toplevels_are_the_lists_identifiers_and_app_ids() {
        use crate::testkit::client::{ContentKind, ShmContents};

        let mut target = Target::with_one_output();
        let all = Request::DebugToplevels { focused: false };
        let focused = Request::DebugToplevels { focused: true };
        let none: reply::Toplevels = reply::decode(ok(target.answer(all.clone()))).unwrap();
        assert_eq!(none.toplevels, []);
        assert_eq!(error(target.answer(focused.clone())).0, ErrorCode::NotFound);

        let fixture = &mut target.fixture;
        let mut app = fixture.connect().unwrap();
        for (app_id, content) in [("foot", None), ("firefox", Some(ContentKind::Video))] {
            fixture
                .map_toplevel_with(&mut app, ShmContents::Zero, |client, toplevel| {
                    client.set_app_id(toplevel, app_id)?;
                    if let Some(content) = content {
                        client.set_content_type(toplevel, content)?;
                    }
                    client.set_title(toplevel, "a secret title")
                })
                .unwrap();
        }
        let mut lister = fixture.connect().unwrap();
        lister.bind_toplevel_list().unwrap();
        fixture.settle(&mut [&mut app, &mut lister]).unwrap();
        let told = lister.foreign_toplevels();

        let payload = ok(target.answer(all));
        assert!(!payload.to_string().contains("secret"), "{payload}");
        let listed: reply::Toplevels = reply::decode(payload).unwrap();
        let expected: Vec<reply::Toplevel> = told
            .iter()
            .map(|t| reply::Toplevel {
                id: t.identifier.clone(),
                app_id: t.app_id.clone(),
                content_type: if t.app_id == "firefox" {
                    "video"
                } else {
                    "none"
                }
                .into(),
            })
            .collect();
        assert_eq!(listed.toplevels, expected);
        assert_eq!(
            expected
                .iter()
                .map(|t| t.app_id.as_str())
                .collect::<Vec<_>>(),
            ["foot", "firefox"]
        );

        let focus = target.fixture.state().windows().focus();
        assert!(focus.is_some());
        let focused_app = target
            .fixture
            .state()
            .windows()
            .world()
            .windows
            .into_iter()
            .find(|w| Some(w.id) == focus)
            .unwrap()
            .facts
            .app_id;
        let one: reply::Toplevels = reply::decode(ok(target.answer(focused))).unwrap();
        assert_eq!(
            one.toplevels,
            expected
                .into_iter()
                .filter(|t| t.app_id == focused_app)
                .collect::<Vec<_>>()
        );
    }

    /// m6-plan 3 の 49 (`kokectl debug ui`): every mapped toplevel by the identifier of
    /// `debug toplevels`, in the order they mapped; a window asked for alone, or `not_found`
    /// for an identifier no mapped toplevel has; never a title. The loop data holds the
    /// decorations as the app holds them (wave 3b's integration): no window is `unknown`,
    /// and the counts are the windows', the motion's and the draw path's (J-4422).
    #[test]
    fn debug_ui_names_the_windows_as_debug_toplevels_does() {
        use crate::testkit::client::ShmContents;

        let mut target = Target::with_one_output();
        let none: reply::Ui = reply::decode(ok(target.answer(Request::DebugUi {
            window: None,
            text_page: None,
        })))
        .unwrap();
        assert_eq!(none.windows, []);

        let fixture = &mut target.fixture;
        let mut app = fixture.connect().unwrap();
        for app_id in ["foot", "mpv"] {
            fixture
                .map_toplevel_with(&mut app, ShmContents::Zero, |client, toplevel| {
                    client.set_app_id(toplevel, app_id)?;
                    client.set_title(toplevel, "a secret title")
                })
                .unwrap();
        }
        fixture.settle(&mut [&mut app]).unwrap();
        let listed: reply::Toplevels =
            reply::decode(ok(target.answer(Request::DebugToplevels { focused: false }))).unwrap();

        let payload = ok(target.answer(Request::DebugUi {
            window: None,
            text_page: None,
        }));
        assert!(!payload.to_string().contains("secret"), "{payload}");
        let all: reply::Ui = reply::decode(payload).unwrap();
        let named: Vec<(String, String)> = all
            .windows
            .iter()
            .map(|w| (w.id.clone(), w.app_id.clone()))
            .collect();
        let expected: Vec<(String, String)> = listed
            .toplevels
            .iter()
            .map(|t| (t.id.clone(), t.app_id.clone()))
            .collect();
        assert_eq!(named, expected);
        assert!(all.windows.iter().all(|w| w.shows != "unknown"), "{all:?}");
        // The counts (J-4422): the windows', the motion's and the draw path's; this session
        // keeps no last good copy.
        let counts: Vec<&str> = all.counts.iter().map(|c| c.name.as_str()).collect();
        for name in ["nodes", "moving", "tracks", "fading", "ops_cut"] {
            assert!(counts.contains(&name), "{name}: {counts:?}");
        }
        assert!(
            counts.iter().all(|name| !name.starts_with("copy_")),
            "{counts:?}"
        );

        let mpv = expected[1].0.clone();
        let one: reply::Ui = reply::decode(ok(target.answer(Request::DebugUi {
            window: Some(mpv.as_str().into()),
            text_page: None,
        })))
        .unwrap();
        assert_eq!(one.windows.len(), 1);
        assert_eq!(one.windows[0].id, mpv);
        let (code, _) = error(target.answer(Request::DebugUi {
            window: Some("nobody.0".into()),
            text_page: None,
        }));
        assert_eq!(code, ErrorCode::NotFound);
    }

    /// The payload of a success.
    fn ok(response: Response) -> Value {
        match response {
            Response::Ok(value) => value,
            error => panic!("{error:?}"),
        }
    }

    /// The code and the message of a failure.
    fn error(response: Response) -> (ErrorCode, String) {
        match response {
            Response::Error { code, message } => (code, message),
            ok => panic!("{ok:?}"),
        }
    }

    fn scale(value: f64) -> Scale120 {
        Scale120::from_f64_rounded(value).unwrap()
    }

    #[test]
    fn version_is_kokewms_and_the_contracts() {
        let mut target = Target::with_one_output();
        let version: Version = reply::decode(ok(target.answer(Request::Version))).unwrap();
        assert_eq!(
            version,
            Version {
                compositor: env!("CARGO_PKG_VERSION").into(),
                protocol: PROTOCOL_VERSION,
            }
        );
    }

    #[test]
    fn the_census_is_the_states() {
        let mut target = Target::with_one_output();
        let _client = target.fixture.connect().unwrap();
        let expected: Vec<CensusKind> = target
            .fixture
            .census()
            .iter()
            .map(|(key, tally)| CensusKind {
                name: key.name().into(),
                count: tally.count,
                bytes: tally.bytes,
            })
            .collect();
        assert!(
            expected.iter().any(|k| k.name == "clients" && k.count == 1),
            "{expected:?}"
        );

        let census: Census = reply::decode(ok(target.answer(Request::DebugCensus))).unwrap();

        assert_eq!(census.kinds, expected);
    }

    #[test]
    fn outputs_are_the_outputs_table_in_order() {
        let mut fixture = Fixture::two_outputs().unwrap();
        let second = fixture.output_ids()[1];
        let moved = OutputFrame::new(
            Point::new(1280, 100),
            Size::new(1280, 800).unwrap(),
            Scale120::ONE,
            Transform::Flipped90,
        )
        .unwrap();
        fixture.change_output_of(second, moved);
        let mut target = Target::new(fixture);

        let outputs: Outputs = reply::decode(ok(target.answer(Request::Outputs))).unwrap();

        let output = |name: &str,
                      mode: (i32, i32),
                      scale,
                      transform: &str,
                      at: (i32, i32),
                      size: (i32, i32)| {
            Output {
                name: name.into(),
                make: "kokeWM".into(),
                model: "fixture".into(),
                serial: String::new(),
                mode: Mode {
                    width: mode.0,
                    height: mode.1,
                    refresh_mhz: Some(60_000),
                },
                scale,
                transform: transform.into(),
                x: at.0,
                y: at.1,
                width: size.0,
                height: size.1,
                hdr: false,
                sdr_white: None,
                is_virtual: false,
            }
        };
        assert_eq!(
            outputs.outputs,
            [
                output(
                    "fixture-1",
                    (1920, 1200),
                    1.5,
                    "normal",
                    (0, 0),
                    (1280, 800)
                ),
                output(
                    "fixture-2",
                    (1280, 800),
                    1.0,
                    "flipped-90",
                    (1280, 100),
                    (800, 1280)
                ),
            ]
        );
    }

    /// Each output tells whether it shows HDR, and then its SDR white (kokeWM's default
    /// when none was asked for).
    #[test]
    fn outputs_tell_their_hdr_state() {
        let mut target = Target::new(Fixture::two_outputs().unwrap());
        let heads: Vec<HeadId> = target
            .state_mut()
            .outputs
            .iter()
            .map(|(_, entry)| entry.head)
            .collect();
        let hdr_state = |target: &mut Target| {
            let outputs: Outputs = reply::decode(ok(target.answer(Request::Outputs))).unwrap();
            outputs
                .outputs
                .iter()
                .map(|o| (o.hdr, o.sdr_white))
                .collect::<Vec<_>>()
        };
        assert_eq!(hdr_state(&mut target), [(false, None), (false, None)]);

        target.colors = vec![(heads[1], DesiredColor::Hdr(ColorOverrides::default()))];
        assert_eq!(hdr_state(&mut target), [(false, None), (true, Some(203.0))]);
        target.colors = vec![(
            heads[0],
            DesiredColor::Hdr(ColorOverrides {
                reference_white: Some(Nits::new(250.0).unwrap()),
                ..ColorOverrides::default()
            }),
        )];
        assert_eq!(hdr_state(&mut target), [(true, Some(250.0)), (false, None)]);
    }

    #[test]
    fn config_reload_reloads_or_says_why_the_current_configuration_stays() {
        let mut target = Target::with_one_output();
        let (code, _) = error(target.answer(Request::ConfigReload));
        assert_eq!(code, ErrorCode::Unsupported, "no configuration directory");

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CONFIG_FILE);
        target
            .state_mut()
            .start_config(Some(dir.path().to_owned()), ModContext::Tty);
        let (code, message) = error(target.answer(Request::ConfigReload));
        assert_eq!(code, ErrorCode::NotFound, "{message}");
        assert!(message.contains(CONFIG_FILE), "{message}");

        fs::write(&file, "[cursor]\nsize = 48\n").unwrap();
        let response = target.answer(Request::ConfigReload);
        assert_eq!(response, Response::Ok(Value::Null));
        assert_eq!(target.fixture.state().config().cursor.size, Some(48));

        fs::write(&file, "[cursor]\nsize = 0\n").unwrap();
        let (code, message) = error(target.answer(Request::ConfigReload));
        assert_eq!(code, ErrorCode::Refused);
        assert!(message.contains("cursor.size"), "{message}");
        assert_eq!(
            target.fixture.state().config().cursor.size,
            Some(48),
            "the current one stays"
        );

        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let (code, message) = error(target.answer(Request::ConfigReload));
        assert_eq!(code, ErrorCode::Failed, "{message}");
        assert_eq!(target.fixture.state().config().cursor.size, Some(48));
    }

    /// m2-plan O3: `output NAME scale SCALE [--save]` asks the backend to change that
    /// monitor's scale (saved if asked), and answers `null` once it did.
    #[test]
    fn output_scale_changes_the_monitors_scale() {
        let mut target = Target::with_one_output();

        let saved = target.answer(Request::OutputScale {
            output: "DP-2".into(),
            scale: 1.5,
            save: true,
        });
        let thirds = target.answer(Request::OutputScale {
            output: "DP-4".into(),
            scale: 1.333_333_333,
            save: false,
        });

        assert_eq!(saved, Response::Ok(Value::Null));
        assert_eq!(thirds, Response::Ok(Value::Null));
        let change = |output: &str, value, save| OutputChange {
            output: output.into(),
            settings: OutputSettings {
                scale: Some(scale(value)),
                ..OutputSettings::default()
            },
            save,
        };
        assert_eq!(
            target.changes,
            [change("DP-2", 1.5, true), change("DP-4", 4.0 / 3.0, false)]
        );
    }

    /// A scale kokeWM cannot show exactly (not a whole number of 120ths, or out of range) is
    /// refused with the reason, and the backend is not asked.
    #[test]
    fn a_scale_kokewm_cannot_show_exactly_is_refused_before_the_backend_is_asked() {
        let mut target = Target::with_one_output();
        for value in [1.333, 1.0001, 0.001, 17.0, -1.0, f64::NAN, f64::INFINITY] {
            let (code, message) = error(target.answer(Request::OutputScale {
                output: "DP-2".into(),
                scale: value,
                save: true,
            }));
            assert_eq!(code, ErrorCode::Refused, "{value}: {message}");
            assert!(message.contains(&value.to_string()), "{value}: {message}");
        }
        let (_, message) = error(target.answer(Request::OutputScale {
            output: "DP-2".into(),
            scale: 1.333,
            save: false,
        }));
        assert!(message.contains("1.3333"), "the nearest: {message}");
        assert!(target.changes.is_empty(), "{:?}", target.changes);
    }

    /// m2-plan O3: why the backend did not change an output, with the code kokectl reads.
    #[test]
    fn a_change_the_backend_does_not_make_says_why() {
        let steps = |error: fn() -> ControlError| {
            OutputChangeError::StepsRefused(vec![RefusedOutputStep {
                output: "DP-4".into(),
                step: Step::Power(Power::Off),
                error: error(),
            }])
        };
        let table: Vec<(OutputChangeError, ErrorCode, &str)> = vec![
            (
                OutputChangeError::Unsupported,
                ErrorCode::Unsupported,
                "backend",
            ),
            (
                OutputChangeError::UnknownOutput("DP-9".into()),
                ErrorCode::NotFound,
                "DP-9",
            ),
            (OutputChangeError::Paused, ErrorCode::Refused, "paused"),
            (
                OutputChangeError::Refused(ConfigureOutputsError::Rules(PlanError::HdrRefresh {
                    head: HeadId(521),
                    refresh_mhz: 143_998,
                    max_mhz: 60_000,
                })),
                ErrorCode::Refused,
                "143.998 Hz",
            ),
            (
                OutputChangeError::StepsRefused(vec![RefusedOutputStep {
                    output: "DP-2".into(),
                    step: Step::Color(DesiredColor::Hdr(ColorOverrides::default())),
                    error: ControlError::Refused("KMS refused the color state".into()),
                }]),
                ErrorCode::Refused,
                "the backend refused DP-2's HDR: KMS refused the color state",
            ),
            (
                OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Configure(
                    ConfigureError::Refused {
                        head: HeadId(521),
                        reason: "no bandwidth".into(),
                    },
                ))),
                ErrorCode::Refused,
                "no bandwidth",
            ),
            (
                OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Configure(
                    ConfigureError::RollbackFailed {
                        head: HeadId(521),
                        reason: "no bandwidth".into(),
                        cause: crate::output::configure::FirstFailure::Kms,
                        off: vec![HeadId(535)],
                        not_yet: Vec::new(),
                    },
                ))),
                ErrorCode::Failed,
                "could not be turned on again",
            ),
            (
                OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Configure(
                    ConfigureError::RollbackFailed {
                        head: HeadId(521),
                        reason: "its first frame: rendering failed: out of memory".into(),
                        cause: crate::output::configure::FirstFailure::Other,
                        off: vec![HeadId(521)],
                        not_yet: Vec::new(),
                    },
                ))),
                ErrorCode::Failed,
                "HeadId(521) could not be lit: its first frame: rendering failed",
            ),
            (
                OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Unsupported)),
                ErrorCode::Unsupported,
                "cannot",
            ),
            (
                steps(|| ControlError::Unsupported),
                ErrorCode::Unsupported,
                "DP-4's power off",
            ),
            (
                steps(|| ControlError::Refused("the seat said no".into())),
                ErrorCode::Refused,
                "the seat said no",
            ),
            (
                OutputChangeError::NotSaved(ProfilesError::NoDirectory),
                ErrorCode::Failed,
                "not saved",
            ),
        ];
        let mut target = Target::with_one_output();
        for (refusal, code, says) in table {
            let what = format!("{refusal:?}");
            target.refusal = Some(refusal);

            let (got, message) = error(target.answer(Request::OutputScale {
                output: "DP-2".into(),
                scale: 2.0,
                save: false,
            }));

            assert_eq!(got, code, "{what}: {message}");
            assert!(message.contains(says), "{what}: {message}");
        }
    }

    /// m2-plan O3: `output NAME|* power on|off` asks the backend to power that output, or
    /// all of them; a power the backend cannot set is refused with the reason.
    #[test]
    fn output_power_powers_the_selected_outputs() {
        let mut target = Target::with_one_output();

        let all_off = target.answer(Request::OutputPower {
            output: OutputSelector::All,
            on: false,
        });
        let one_on = target.answer(Request::OutputPower {
            output: OutputSelector::Named("DP-4".into()),
            on: true,
        });
        target.refusal = Some(OutputChangeError::StepsRefused(vec![RefusedOutputStep {
            output: "DP-4".into(),
            step: Step::Power(Power::Off),
            error: ControlError::Unsupported,
        }]));
        let (code, message) = error(target.answer(Request::OutputPower {
            output: OutputSelector::Named("DP-4".into()),
            on: false,
        }));

        assert_eq!(all_off, Response::Ok(Value::Null));
        assert_eq!(one_on, Response::Ok(Value::Null));
        assert_eq!(
            (code, message.contains("DP-4's power off")),
            (ErrorCode::Unsupported, true),
            "{message}"
        );
        let power = |outputs, power| PowerChange { outputs, power };
        assert_eq!(
            target.powers,
            [
                power(OutputSet::All, Power::Off),
                power(OutputSet::One("DP-4".into()), Power::On),
                power(OutputSet::One("DP-4".into()), Power::Off),
            ]
        );
    }

    /// m2-plan O3: `policy restart` and `ime restart` restart their service; without one,
    /// they say that kokeWM runs none.
    #[test]
    fn a_restart_restarts_its_service_or_says_none_runs() {
        let mut target = Target::with_one_output();
        target.services = vec![ServiceId::PolicyHost];

        let policy = target.answer(Request::PolicyRestart);
        let (code, message) = error(target.answer(Request::ImeRestart));

        assert_eq!(policy, Response::Ok(Value::Null));
        assert_eq!(code, ErrorCode::NotFound);
        assert!(message.contains("input method"), "{message}");
        assert_eq!(target.restarts, [ServiceId::PolicyHost]);

        target.services = vec![ServiceId::InputMethod];
        let ime = target.answer(Request::ImeRestart);
        let (code, message) = error(target.answer(Request::PolicyRestart));

        assert_eq!(ime, Response::Ok(Value::Null));
        assert_eq!(code, ErrorCode::NotFound);
        assert!(message.contains("policy"), "{message}");
        assert_eq!(
            target.restarts,
            [ServiceId::PolicyHost, ServiceId::InputMethod]
        );
    }

    /// A message no policy process can take says why (one it takes: `policy::tests::tier8`).
    #[test]
    fn a_message_without_a_policy_process_is_refused() {
        let mut target = Target::with_one_output();
        let message = |name: &str| Request::PolicyMessage {
            name: name.into(),
            body: "42".into(),
        };
        let answered = |target: &mut Target, name| error(target.answer(message(name)));
        let (code, why) = answered(&mut target, "volume");
        assert_eq!(code, ErrorCode::Refused);
        assert!(why.contains("no policy process answers"), "{why}");
        target.state_mut().policy_given_up();
        let (code, why) = answered(&mut target, "volume");
        assert_eq!(code, ErrorCode::Refused);
        assert!(why.contains("gave up"), "{why}");
        assert_eq!(answered(&mut target, "").0, ErrorCode::BadRequest);
        assert_eq!(answered(&mut target, "a\nb").0, ErrorCode::BadRequest);
    }

    /// A message is answered for once the connection to the policy process took it, so
    /// `kokectl` ends with an error where that broke.
    #[test]
    fn a_message_the_connection_does_not_take_is_refused() {
        let mut target = Target::with_one_output();
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let conn = target.state_mut().connect_policy(ours).expect("connected");
        host.hello_in(8);
        assert!(target.state_mut().policy_readable(conn));
        let message = || Request::PolicyMessage {
            name: "volume".into(),
            body: "42".into(),
        };
        assert_eq!(target.answer(message()), Response::Ok(Value::Null));

        // The host goes, which no loop has seen yet.
        drop(host);
        let (code, why) = error(target.answer(message()));
        assert_eq!(code, ErrorCode::Refused);
        assert!(why.contains("connection to the policy process"), "{why}");
    }

    /// m2-plan 4.8 (O3 with I5): `ime restart` whose start check refuses (another fcitx5
    /// owns the bus name) is `refused`, with the reason.
    #[test]
    fn a_restart_its_start_check_refuses_is_refused_with_the_reason() {
        let mut target = Target::with_one_output();
        target.services = vec![ServiceId::InputMethod];
        target.restart_refusal = Some("org.fcitx.Fcitx5 is owned by pid 4242".into());

        let (code, message) = error(target.answer(Request::ImeRestart));

        assert_eq!(code, ErrorCode::Refused);
        assert!(message.contains("pid 4242"), "{message}");
    }

    fn hdr_request(on: bool, sdr_white: Option<f64>, save: bool) -> Request {
        Request::OutputHdr {
            output: "DP-2".into(),
            on,
            sdr_white,
            peak: None,
            min: None,
            save,
        }
    }

    /// `output DP-2 hdr on|off [--peak N] [--min N] [--save]`.
    fn display_request(on: bool, peak: Option<f64>, min: Option<f64>, save: bool) -> Request {
        Request::OutputHdr {
            output: "DP-2".into(),
            on,
            sdr_white: None,
            peak,
            min,
            save,
        }
    }

    /// m2-plan O8: `output NAME hdr on|off [--sdr-white N] [--save]` asks the backend to
    /// change that monitor's color (HDR10 or SDR, and its SDR white when given; the white
    /// it has otherwise), saved if asked, and answers `null` once it did.
    #[test]
    fn output_hdr_changes_the_monitors_color() {
        let mut target = Target::with_one_output();

        let on = target.answer(hdr_request(true, Some(250.0), true));
        let off = target.answer(hdr_request(false, None, false));

        assert_eq!(on, Response::Ok(Value::Null));
        assert_eq!(off, Response::Ok(Value::Null));
        let change = |hdr, sdr_white: Option<f64>, save| OutputChange {
            output: "DP-2".into(),
            settings: OutputSettings {
                hdr: Some(hdr),
                sdr_white: sdr_white.map(|white| Nits::new(white).unwrap()),
                ..OutputSettings::default()
            },
            save,
        };
        assert_eq!(
            target.changes,
            [change(true, Some(250.0), true), change(false, None, false)]
        );
    }

    /// m5b-plan H1a: `output NAME hdr toggle [--sdr-white N] [--save]` asks the backend for
    /// HDR10 of a monitor that shows SDR and for SDR of one that shows HDR (as `outputs` tells
    /// it), with the luminances given, saved if asked; an output that shows nothing is
    /// `not_found`, and the backend is not asked.
    #[test]
    fn output_hdr_toggle_asks_for_the_color_the_monitor_does_not_show() {
        let mut target = Target::with_one_output();
        let name = target
            .fixture
            .state()
            .outputs
            .iter()
            .next()
            .expect("an output")
            .1;
        let name = name.identity.connector.clone();
        let toggle = |sdr_white: Option<f64>, save| Request::OutputHdrToggle {
            output: name.clone(),
            sdr_white,
            peak: None,
            min: None,
            save,
        };

        let on = target.answer(toggle(Some(250.0), true));
        target.colors = vec![(HeadId(0), DesiredColor::Hdr(ColorOverrides::default()))];
        let off = target.answer(toggle(None, false));

        assert_eq!(
            (on, off),
            (Response::Ok(Value::Null), Response::Ok(Value::Null))
        );
        let change = |hdr, sdr_white: Option<f64>, save| OutputChange {
            output: name.clone(),
            settings: OutputSettings {
                hdr: Some(hdr),
                sdr_white: sdr_white.map(|white| Nits::new(white).unwrap()),
                ..OutputSettings::default()
            },
            save,
        };
        assert_eq!(
            target.changes,
            [change(true, Some(250.0), true), change(false, None, false)]
        );
        target.changes.clear();
        let unknown = Request::OutputHdrToggle {
            output: "DP-9".into(),
            sdr_white: None,
            peak: None,
            min: None,
            save: false,
        };
        let (code, message) = error(target.answer(unknown));
        assert_eq!(code, ErrorCode::NotFound, "{message}");
        assert!(message.contains("DP-9"), "{message}");
        assert!(target.changes.is_empty());
    }

    /// m5b-plan Q4 (s10-check): `output NAME color` answers the image description the
    /// output is advertised with (m5b-tables 1.4); an output that shows nothing is
    /// `not_found`.
    #[test]
    fn output_color_answers_the_description_the_output_is_advertised_with() {
        let mut target = Target::with_one_output();
        let (id, entry) = target
            .fixture
            .state()
            .outputs
            .iter()
            .next()
            .expect("an output");
        let name = entry.identity.connector.clone();
        let hdr = koke_color::OutputColor::Hdr10 {
            reference_white: Nits::new(250.0).unwrap(),
            display: koke_color::DisplayLuminance {
                peak: Nits::new(1107.1).unwrap(),
                max_frame_average: Nits::new(972.2).unwrap(),
                min: Nits::new(0.1064).unwrap(),
            },
        };
        target.fixture.state_mut().output_color_presented(
            id,
            crate::app::color::outputs::output_description(&hdr, koke_color::Primaries::BT2020),
        );

        let answered = target.answer(Request::OutputColor {
            output: name.clone(),
        });

        let Response::Ok(payload) = answered else {
            panic!("{answered:?}");
        };
        let color: reply::OutputColor = reply::decode(payload).expect("an output color");
        assert_eq!(color.name, name);
        assert_eq!(
            (color.tf.as_str(), color.primaries_named.as_deref()),
            ("st2084_pq", Some("bt2020"))
        );
        assert_eq!(
            [
                color.luminance.min,
                color.luminance.max,
                color.luminance.reference
            ],
            [0.0, 10_000.0, 250.0]
        );
        assert_eq!(color.primaries.red, [0.708, 0.292]);
        assert_eq!(color.target_primaries.white, [0.3127, 0.329]);
        assert_eq!(
            [color.target_luminance.min, color.target_luminance.max],
            [0.1064, 1107.1]
        );
        assert_eq!(
            (color.target_max_cll, color.target_max_fall),
            (Some(1107.1), Some(972.2))
        );
        let (code, message) = error(target.answer(Request::OutputColor {
            output: "DP-9".into(),
        }));
        assert_eq!(code, ErrorCode::NotFound, "{message}");
    }

    /// An SDR white kokeWM does not take (outside 80 to 480 cd/m²) is refused with the
    /// range, and the backend is not asked.
    #[test]
    fn an_sdr_white_kokewm_does_not_take_is_refused_before_the_backend_is_asked() {
        let mut target = Target::with_one_output();
        for white in [79.9, 480.5, 0.0, -203.0, f64::NAN, f64::INFINITY] {
            let (code, message) = error(target.answer(hdr_request(true, Some(white), true)));
            assert_eq!(code, ErrorCode::Refused, "{white}: {message}");
            assert!(
                message.contains(&white.to_string()) && message.contains("80"),
                "{white}: {message}"
            );
        }
        assert!(target.changes.is_empty(), "{:?}", target.changes);
    }

    /// m5b-plan W6: `--peak` and `--min` change the monitor's HDR peak and minimum over its
    /// EDID's, as the SDR white is changed: kept when given with `off`, saved if asked.
    #[test]
    fn output_hdr_changes_the_displays_peak_and_minimum() {
        let mut target = Target::with_one_output();

        let on = target.answer(display_request(true, Some(600.0), Some(0.0), true));
        let off = target.answer(display_request(false, None, Some(0.05), false));

        assert_eq!(on, Response::Ok(Value::Null));
        assert_eq!(off, Response::Ok(Value::Null));
        let nits = |cd: f64| Nits::new(cd).unwrap();
        assert_eq!(
            target.changes,
            [
                OutputChange {
                    output: "DP-2".into(),
                    settings: OutputSettings {
                        hdr: Some(true),
                        peak: Some(nits(600.0)),
                        min: Some(nits(0.0)),
                        ..OutputSettings::default()
                    },
                    save: true,
                },
                OutputChange {
                    output: "DP-2".into(),
                    settings: OutputSettings {
                        hdr: Some(false),
                        min: Some(nits(0.05)),
                        ..OutputSettings::default()
                    },
                    save: false,
                },
            ]
        );
    }

    /// A peak outside 80 to 10000 cd/m², or a minimum outside 0 to 5, is refused with the
    /// range, and the backend is not asked.
    #[test]
    fn a_peak_or_minimum_kokewm_does_not_take_is_refused_before_the_backend_is_asked() {
        let mut target = Target::with_one_output();
        for peak in [79.9, 10_000.5, 0.0, -600.0, f64::NAN, f64::INFINITY] {
            let request = display_request(true, Some(peak), None, true);
            let (code, message) = error(target.answer(request));
            assert_eq!(code, ErrorCode::Refused, "{peak}: {message}");
            assert!(
                message.contains(&peak.to_string()) && message.contains("10000"),
                "{peak}: {message}"
            );
        }
        for min in [-0.001, 5.5, f64::NAN, f64::NEG_INFINITY] {
            let request = display_request(true, Some(1000.0), Some(min), true);
            let (code, message) = error(target.answer(request));
            assert_eq!(code, ErrorCode::Refused, "{min}: {message}");
            assert!(
                message.contains(&min.to_string()) && message.contains(" 5"),
                "{min}: {message}"
            );
        }
        assert!(target.changes.is_empty(), "{:?}", target.changes);
    }

    /// m2-plan O8 (3.24): the refusal of the rules names the output, the refresh and the
    /// limit, and where the limit is set.
    #[test]
    fn hdr_above_the_rules_refresh_is_refused_with_the_reason() {
        let mut target = Target::with_one_output();
        target.refusal = Some(OutputChangeError::Rules {
            output: "DP-2".into(),
            error: PlanError::HdrRefresh {
                head: HeadId(521),
                refresh_mhz: 143_998,
                max_mhz: 60_000,
            },
        });

        let (code, message) = error(target.answer(hdr_request(true, None, true)));

        assert_eq!(code, ErrorCode::Refused, "{message}");
        for says in ["DP-2", "143.998 Hz", "60 Hz", "hdr_max_refresh_hz"] {
            assert!(message.contains(says), "{says}: {message}");
        }
    }

    /// `debug gpu-lost` is refused with `unsupported` unless `--debug-allow-gpu-lost` was
    /// given, and nothing is injected (m3-plan Z2, 3 の 7).
    #[test]
    fn debug_gpu_lost_is_refused_without_the_flag() {
        let mut target = Target::with_one_output();
        let (code, message) = error(target.answer(Request::DebugGpuLost));
        assert_eq!(code, ErrorCode::Unsupported, "{message}");
        assert!(
            message.contains("--debug-allow-gpu-lost"),
            "names the flag: {message}"
        );
        assert_eq!(target.gpu_lost_injections, 0, "nothing was injected");
    }

    /// With the flag, `debug gpu-lost` injects a loss and answers with success.
    #[test]
    fn debug_gpu_lost_injects_a_loss_with_the_flag() {
        let mut target = Target::with_one_output();
        target.allow_gpu_lost = true;
        assert_eq!(ok(target.answer(Request::DebugGpuLost)), Value::Null);
        assert_eq!(target.gpu_lost_injections, 1);
    }

    /// ADR-049: `input-devices` tells what each device is, the entries for it, what it took,
    /// and what a tablet spans; a backend that reads no devices has none.
    #[test]
    fn input_devices_tells_what_each_is_set_to_and_what_a_tablet_spans() {
        use crate::app::input::report::{DeviceReport, SettingReport};
        use crate::input::switch::Switch;
        use crate::input::tablet::TabletInfo;
        use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
        use crate::input::{DeviceId, DeviceInfo, InputEvent, Integration};

        let mut target = Target::new(Fixture::two_outputs().unwrap());
        let list = |target: &mut Target| -> Vec<reply::InputDevice> {
            let list: reply::InputDevices =
                reply::decode(ok(target.answer(Request::InputDevices))).unwrap();
            assert_eq!(list.left_out, 0);
            list.devices
        };
        assert_eq!(list(&mut target), []);

        let text = "[[input.device]]\nname = 'nothing'\n\
                    [[input.device]]\nkind = 'tablet'\ntablet = { output = 'away' }";
        let config = crate::config::parse(text).expect("valid");
        target.fixture.use_config(config);
        let mouse = DeviceInfo {
            pointer: true,
            usb_id: Some((0x046d, 0xc08b)),
            integration: Integration::External,
            ..DeviceInfo::new(DeviceId(1), "a\u{1b}[2J mouse")
        };
        let tablet = DeviceInfo {
            size_mm: Some([224.0, 148.0]),
            tablet: Some(TabletInfo::default()),
            ..DeviceInfo::new(DeviceId(2), "a tablet")
        };
        let lid = DeviceInfo {
            lid: true,
            ..DeviceInfo::new(DeviceId(3), "a lid")
        };
        let panel = DeviceInfo {
            touch: true,
            ..DeviceInfo::new(DeviceId(4), "a panel")
        };
        for placed in [&tablet, &panel] {
            (target.fixture).inject(InputEvent::DeviceAdded(placed.clone()));
        }
        let refused = Some("the device does not support it".to_owned());
        target.devices = vec![
            DeviceReport {
                info: mouse,
                settings: vec![SettingReport {
                    key: "natural_scroll",
                    value: "true".into(),
                    refused: refused.clone(),
                }],
                switches: Vec::new(),
                waits: false,
            },
            DeviceReport {
                info: tablet,
                settings: Vec::new(),
                switches: Vec::new(),
                waits: false,
            },
            DeviceReport {
                info: lid,
                settings: Vec::new(),
                switches: vec![(Switch::Lid, true)],
                waits: false,
            },
            DeviceReport {
                info: panel,
                settings: Vec::new(),
                switches: Vec::new(),
                waits: false,
            },
        ];
        let devices = list(&mut target);
        assert_eq!(
            devices[0],
            reply::InputDevice {
                name: "a\u{fffd}[2J mouse".into(),
                vendor: Some(0x046d),
                product: Some(0xc08b),
                kinds: vec!["mouse".into()],
                integration: Some("external".into()),
                settings: vec![reply::InputSetting {
                    key: "natural_scroll".into(),
                    value: "true".into(),
                    refused,
                }],
                ..reply::InputDevice::default()
            }
        );
        assert_eq!(devices[1].kinds, ["tablet"]);
        assert_eq!(devices[1].entries, [1]);
        assert_eq!(devices[2].kinds, ["switch"]);
        let closed = reply::InputSwitch {
            name: "lid".into(),
            on: true,
        };
        assert_eq!(devices[2].switches, [closed]);
        let mapping = |output: Option<&str>, reason: &str| {
            Some(reply::InputMapping {
                output: output.map(Into::into),
                reason: reason.into(),
            })
        };
        assert_eq!(devices[1].mapping, mapping(None, "not-connected"));
        let output = |device: &reply::InputDevice| {
            let mut settings = device.settings.iter();
            settings
                .find(|s| s.key == "output")
                .map(|s| s.value.clone())
        };
        assert_eq!(output(&devices[1]).as_deref(), Some("\"away\""));
        assert_eq!(devices[3].kinds, ["touchscreen"]);
        assert_eq!(devices[3].mapping, mapping(None, "own-unknown"));
        assert_eq!(output(&devices[3]).as_deref(), Some("\"auto\""));

        let second = (target.state_mut().outputs.iter()).nth(1).unwrap();
        let second = second.1.output.name();
        let text = format!("[input.tablet]\noutput = '{second}'");
        let config = crate::config::parse(&text).expect("valid");
        target.fixture.use_config(config);
        let devices = list(&mut target);
        assert!(devices[1].entries.is_empty());
        assert_eq!(devices[1].mapping, mapping(Some(&second), "configured"));
        assert!(!devices[1].waits);

        // A reload while a finger is on the panel, and the mouse's in libinput's hands.
        let down = TouchFrame {
            screen: DeviceId(4),
            changes: vec![FingerChange {
                slot: 0,
                action: FingerAction::Down([0.5, 0.5]),
            }],
            time_us: 0,
        };
        target.fixture.inject(InputEvent::Touch(down));
        let config = crate::config::parse("[input.touch]\noutput = 'focused'").expect("valid");
        target.fixture.use_config(config);
        target.devices[0].waits = true;
        let devices = list(&mut target);
        let waits: Vec<bool> = devices.iter().map(|device| device.waits).collect();
        assert_eq!(waits, [true, false, false, true]);
        assert_eq!(output(&devices[3]).as_deref(), Some("\"auto\""), "as it is");
    }

    /// Very many devices, each with a long list of entries for it: the answer goes on one line,
    /// and says how many devices are not on it.
    #[test]
    fn input_devices_lists_those_that_fit_the_line() {
        use crate::app::input::report::DeviceReport;
        use crate::input::{DeviceId, DeviceInfo};

        let mut target = Target::with_one_output();
        let device = |id| DeviceReport {
            info: DeviceInfo::new(DeviceId(id), "one of many"),
            settings: Vec::new(),
            switches: Vec::new(),
            waits: false,
        };
        let listed = |target: &mut Target| {
            let mut codec = koke_ipc::LineCodec::default();
            let answer = target.answer(Request::InputDevices);
            let line = codec.encode(&answer).expect("it fits on a line");
            codec.push(&line);
            let answer = codec.next_value().expect("JSON").expect("a line");
            let list: reply::InputDevices = reply::decode(ok(answer)).expect("devices");
            (list, line.len())
        };
        target.devices = (0..300).map(device).collect();
        let (list, _) = listed(&mut target);
        assert_eq!((list.devices.len(), list.left_out), (256, 44));

        let text = "[[input.device]]\nname = '*'\n".repeat(1100);
        let config = crate::config::parse(&text).expect("valid");
        target.fixture.use_config(config);
        let (list, line) = listed(&mut target);
        assert!(list.devices.len() < 256, "or this tests nothing");
        assert_eq!(list.devices.len() + list.left_out, 300);
        assert_eq!(list.devices[0].entries.len(), 1100, "each is told whole");
        let another = serde_json::to_vec(&list.devices[0]).unwrap().len();
        assert!(line + another > koke_ipc::MAX_LINE, "it is full");
    }

    /// m5a-plan 4.6: `output status` tells each output's VRR, as the backend drives it, in
    /// the order of the outputs table; a backend without VRR says so.
    #[test]
    fn output_status_tells_each_outputs_vrr() {
        let mut target = Target::new(Fixture::two_outputs().unwrap());
        let heads: Vec<(String, HeadId)> = target
            .state_mut()
            .outputs
            .iter()
            .map(|(_, e)| (e.identity.connector.clone(), e.head))
            .collect();
        let without: reply::OutputStatuses =
            reply::decode(ok(target.answer(Request::OutputStatus))).unwrap();
        assert_eq!(without.outputs.len(), 2);
        for (status, (name, _)) in without.outputs.iter().zip(&heads) {
            assert_eq!(&status.name, name);
            assert_eq!(
                status.vrr.unsupported.as_deref(),
                Some("kokeWM drives VRR only on a TTY")
            );
        }

        target.vrr.push((
            heads[0].1,
            VrrReport {
                mode: VrrMode::OnDemand,
                unsupported: None,
                range: Some("48-160 Hz from edid-1.4".into()),
                wanted: true,
                applied: Some(true),
                engaged: Some(VrrReason::Fullscreen),
                needs_modeset: false,
            },
        ));
        let with: reply::OutputStatuses =
            reply::decode(ok(target.answer(Request::OutputStatus))).unwrap();
        assert_eq!(
            with.outputs[0].vrr,
            reply::VrrStatus {
                mode: "on-demand".into(),
                unsupported: None,
                range: Some("48-160 Hz from edid-1.4".into()),
                wanted: true,
                applied: Some(true),
                engaged: Some("fullscreen".into()),
                needs_modeset: false,
            }
        );
        assert!(with.outputs[1].vrr.unsupported.is_some());
    }

    /// J-2859: `output status` lists the client formats the backend's renderer does not
    /// advertise because their start-up check did not finish; none by default.
    #[test]
    fn output_status_lists_the_unchecked_client_formats() {
        use smithay::backend::allocator::{Format, Fourcc, Modifier};

        let mut target = Target::with_one_output();
        let none: reply::OutputStatuses =
            reply::decode(ok(target.answer(Request::OutputStatus))).unwrap();
        assert_eq!(none.unchecked_client_formats, []);
        target.unchecked = vec![
            Format {
                code: Fourcc::Xrgb2101010,
                modifier: Modifier::Linear,
            },
            Format {
                code: Fourcc::Nv12,
                modifier: crate::drm_modifiers::I915_4_TILED,
            },
        ];
        let listed: reply::OutputStatuses =
            reply::decode(ok(target.answer(Request::OutputStatus))).unwrap();
        assert_eq!(
            listed.unchecked_client_formats,
            [
                reply::ClientFormatPair {
                    format: "XR30".into(),
                    modifier: 0,
                },
                reply::ClientFormatPair {
                    format: "NV12".into(),
                    modifier: 0x0100_0000_0000_0009,
                },
            ]
        );
    }

    /// `output NAME vrr MODE [--save]` (J-1339): a runtime change of the monitor's VRR mode,
    /// through the same change of the outputs as the others; refused where the backend drives
    /// no VRR.
    #[test]
    fn output_vrr_changes_the_mode_where_the_backend_drives_vrr() {
        let mut target = Target::with_one_output();
        let head = target.state_mut().outputs.iter().next().unwrap().1.head;
        let name = target
            .state_mut()
            .outputs
            .iter()
            .next()
            .unwrap()
            .1
            .identity
            .connector
            .clone();
        let ask = |mode| Request::OutputVrr {
            output: name.clone(),
            mode,
            save: true,
        };

        let (code, message) = error(target.answer(ask(koke_ipc::VrrMode::Always)));
        assert_eq!(code, ErrorCode::Unsupported, "{message}");
        assert!(target.changes.is_empty());

        target.vrr.push((
            head,
            VrrReport {
                mode: VrrMode::OnDemand,
                unsupported: None,
                range: None,
                wanted: false,
                applied: None,
                engaged: None,
                needs_modeset: false,
            },
        ));
        assert_eq!(
            ok(target.answer(ask(koke_ipc::VrrMode::Always))),
            Value::Null
        );
        assert_eq!(
            target.changes,
            [OutputChange {
                output: name.clone(),
                settings: OutputSettings {
                    vrr: Some(VrrMode::Always),
                    ..OutputSettings::default()
                },
                save: true,
            }]
        );
    }
    #[test]
    fn vrr_pacing_rejects_invalid_and_empty_patches() {
        let mut target = Target::with_one_output();
        let entry = target.state_mut().outputs.iter().next().unwrap().1;
        let head = entry.head;
        let name = entry.identity.connector.clone();
        let request = |max_fps| Request::OutputVrrPacing {
            output: name.clone(),
            limiter: None,
            max_fps,
            headroom_hz: None,
            lfc_compensation: None,
            flicker: None,
            save: false,
        };
        assert_eq!(
            error(target.answer(request(Some(80.0)))).0,
            ErrorCode::Unsupported
        );
        target.vrr.push((
            head,
            VrrReport {
                mode: VrrMode::OnDemand,
                unsupported: None,
                range: None,
                wanted: false,
                applied: None,
                engaged: None,
                needs_modeset: false,
            },
        ));
        for fps in [None, Some(0.0), Some(1001.0), Some(f64::NAN)] {
            assert_eq!(error(target.answer(request(fps))).0, ErrorCode::Refused);
        }
        assert!(target.changes.is_empty());
        assert_eq!(ok(target.answer(request(Some(119.88)))), Value::Null);
        assert_eq!(target.changes[0].settings.vrr_max_fps_mhz, Some(119880));
        assert_eq!(target.changes[0].settings.vrr_limiter, None);
    }
}

#[cfg(test)]
mod timing_tests {
    use super::frame_time;
    use crate::app::frame_times::RecentFrames;
    use crate::app::render_starts::FrameStart;
    use crate::app::stats::StartRecord;
    use crate::output::{FrameId, PresentedFrame};
    use koke_ipc::reply::FlipState;
    use koke_time::MonoTime;
    use koke_timing::{CostClass, Generation, Grid, NowReason, Planned, Start};
    use std::time::Duration;

    #[test]
    fn a_flip_during_present_omits_only_the_unavailable_delay() {
        let at = |ns| MonoTime::from_since_origin(Duration::from_nanos(ns));
        let mut recent = RecentFrames::default();
        for (id, render, submit, stamp) in [(1, 1, 3, 5), (2, 11, 15, 13)] {
            let frame = PresentedFrame {
                id: FrameId(id),
                gpu_work: None,
            };
            recent.submitted(frame, at(render), None, None, at(submit));
            recent.flipped(frame.id, Some(at(stamp)), at(20), true);
        }
        let timing = frame_time(recent.frames().last().unwrap()).timing.unwrap();
        assert_eq!(timing.state, FlipState::Measured);
        assert_eq!(timing.t_flip_ns, Some(13));
        assert_eq!(timing.interval_ns, Some(8));
        assert_eq!(timing.render_to_submit_ns, Some(4));
        assert_eq!(timing.submit_to_flip_ns, None);
    }

    #[test]
    fn timing_uses_the_actual_submission_and_only_compares_fixed_targets() {
        let at = |ns| MonoTime::from_since_origin(Duration::from_nanos(ns));
        let start = FrameStart {
            record: StartRecord {
                planned: Planned {
                    target: at(20),
                    start: Start::Now(NowReason::Cold),
                    overload: false,
                    generation: Generation::default(),
                },
                decided: at(10),
                class: CostClass::Composite,
                estimate: None,
                grid: Grid::Fixed {
                    shown: None,
                    refresh: Duration::from_nanos(10),
                },
            },
            replan: None,
            started: at(10),
        };
        for vrr in [false, true] {
            let mut recent = RecentFrames::default();
            let frame = PresentedFrame {
                id: FrameId(1),
                gpu_work: None,
            };
            recent.submitted(frame, at(11), Some(start), Some(at(8)), at(13));
            let timing = frame_time(recent.frames().next().unwrap()).timing.unwrap();
            assert_eq!(timing.state, FlipState::Pending);
            assert_eq!(timing.commit_to_submit_ns, Some(5));
            assert_eq!(timing.render_to_submit_ns, Some(2));
            assert_eq!(timing.submit_to_flip_ns, None);
            recent.flipped(frame.id, Some(at(17)), at(25), vrr);
            let timing = frame_time(recent.frames().next().unwrap()).timing.unwrap();
            assert_eq!(timing.state, FlipState::Measured);
            assert_eq!(timing.submit_to_flip_ns, Some(4));
            assert_eq!(timing.target_deviation_ns, (!vrr).then_some(-3));
        }
    }
}
