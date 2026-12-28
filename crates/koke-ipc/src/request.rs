// SPDX-License-Identifier: GPL-3.0-or-later
//! What a client asks kokeWM, one JSON object per request, named by its `request` field.

use serde::{Deserialize, Serialize};

use crate::event::EventKind;
use crate::reply::Mode;
use crate::window::{StateChange, WindowSelector, WindowState};

/// One request to kokeWM, as JSON: `{"request":"output_scale","output":"DP-2","scale":1.5,
/// "save":true}`. The fields of each request are those of its variant; `save` may be left
/// out (false) and so may `sdr_white`, `peak` and `min` (kokeWM keeps the ones it has) and
/// `source` (none).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum Request {
    /// The outputs as kokeWM shows them now ([`reply::Outputs`](crate::reply::Outputs)).
    Outputs,
    /// Shows `output` (a connector name) at `scale`; `save` also keeps it in `outputs.toml`.
    OutputScale {
        /// The output's connector name, such as `DP-2`.
        output: String,
        /// The new scale, such as 1.5. kokeWM refuses one it cannot show exactly.
        scale: f64,
        /// Also keep it in `outputs.toml`.
        #[serde(default)]
        save: bool,
    },
    /// Drives `output` in HDR10 (`on`) or SDR, with SDR white at `sdr_white` cd/m² and the
    /// display's peak and minimum luminance at `peak` and `min` cd/m² (over its EDID's) if
    /// given; `save` also keeps it in `outputs.toml`.
    OutputHdr {
        /// The output's connector name.
        output: String,
        /// HDR10 when true, SDR when false.
        on: bool,
        /// The luminance of SDR white in HDR10, in cd/m².
        #[serde(default)]
        sdr_white: Option<f64>,
        /// The display's peak luminance in HDR10, in cd/m², over its EDID's.
        #[serde(default)]
        peak: Option<f64>,
        /// The display's minimum luminance in HDR10, in cd/m², over its EDID's.
        #[serde(default)]
        min: Option<f64>,
        /// Also keep it in `outputs.toml`.
        #[serde(default)]
        save: bool,
    },
    /// Drives `output` in SDR if it shows HDR10, in HDR10 otherwise (m5b-plan H1a), with the
    /// luminances of [`OutputHdr`](Self::OutputHdr) if given; `save` also keeps it in
    /// `outputs.toml`.
    OutputHdrToggle {
        /// The output's connector name.
        output: String,
        /// The luminance of SDR white in HDR10, in cd/m².
        #[serde(default)]
        sdr_white: Option<f64>,
        /// The display's peak luminance in HDR10, in cd/m², over its EDID's.
        #[serde(default)]
        peak: Option<f64>,
        /// The display's minimum luminance in HDR10, in cd/m², over its EDID's.
        #[serde(default)]
        min: Option<f64>,
        /// Also keep it in `outputs.toml`.
        #[serde(default)]
        save: bool,
    },
    /// The image description color-managed clients are told `output` shows
    /// ([`reply::OutputColor`](crate::reply::OutputColor)): the color its screen shows now.
    OutputColor {
        /// The output's connector name.
        output: String,
    },
    /// Powers the selected outputs on or off, keeping their configuration.
    OutputPower {
        /// One output, or all of them.
        output: OutputSelector,
        /// On when true, off when false.
        on: bool,
    },
    /// What `outputs` does not tell of each output: its VRR
    /// ([`reply::OutputStatuses`](crate::reply::OutputStatuses)).
    OutputStatus,
    /// Runs `output`'s VRR as `mode`; `save` also keeps it in `outputs.toml`. Refused by a
    /// kokeWM that drives no VRR (not on a TTY).
    OutputVrr {
        /// The output's connector name.
        output: String,
        /// The mode.
        mode: VrrMode,
        /// Also keep it in `outputs.toml`.
        #[serde(default)]
        save: bool,
    },
    /// Configures opt-in VRR pacing controls on `output` (VRR-aware FPS limiter, refresh
    /// headroom, low-FPS software LFC compensation, flicker mitigation stability policy);
    /// `save` also keeps them in `outputs.toml`. Refused where kokeWM drives no VRR.
    OutputVrrPacing {
        /// The output's connector name.
        output: String,
        /// Enable or disable the VRR-aware FPS limiter.
        #[serde(default)]
        limiter: Option<bool>,
        /// Optional explicit FPS cap in Hz (clamped to effective max minus headroom).
        #[serde(default)]
        max_fps: Option<f64>,
        /// Refresh headroom below effective VRR maximum, in Hz.
        #[serde(default)]
        headroom_hz: Option<f64>,
        /// Enable or disable opt-in low-FPS software LFC compensation.
        #[serde(default)]
        lfc_compensation: Option<bool>,
        /// Flicker-mitigation stability policy (`off`, `clamp`, `hold-fixed`).
        #[serde(default)]
        flicker: Option<FlickerMitigationMode>,
        /// Also keep the changes in `outputs.toml`.
        #[serde(default)]
        save: bool,
    },
    /// Shows the image of the output `source` on `output`, which then has no windows of its
    /// own, or ends that (`source` left out or `null`): `output` shows windows again; `save`
    /// also keeps it in `outputs.toml`. Refused when `output` would mirror itself, a mirror
    /// would be mirrored or `source` is turned off, and by a kokeWM that is not on a TTY.
    OutputMirror {
        /// The connector name of the output that mirrors.
        output: String,
        /// The connector name of the output it mirrors; `None`: it mirrors none.
        #[serde(default)]
        source: Option<String>,
        /// Also keep it in `outputs.toml`.
        #[serde(default)]
        save: bool,
    },
    /// TESTs the outputs as kokeWM wants them now, with `changes`, on the whole display
    /// without applying anything: every output it enables lit anew in its mode
    /// ([`reply::TestedOutputs`](crate::reply::TestedOutputs)). Refused when the rules or
    /// KMS refuse it, and by a kokeWM that drives no KMS device (not on a TTY).
    OutputTest {
        /// What the test changes of the outputs, in order: a later change of an output wins
        /// over an earlier one of what both set.
        #[serde(default)]
        changes: Vec<OutputTestChange>,
    },
    /// Restarts the input method (fcitx5).
    ImeRestart,
    /// Restarts the policy process.
    PolicyRestart,
    /// Sends the policy the message `name` with `body`: text whose meaning is the policy's own,
    /// at most 64 bytes of a name without control characters and 4096 of a body
    /// (`bad_request`). Answered once the connection to the policy process took it, whatever the
    /// policy makes of it; `refused` when no policy process decides now, when the connection
    /// broke, or when too many came in the last second, `unsupported` by one of a contract
    /// without messages.
    PolicyMessage {
        /// What it is about.
        name: String,
        /// Its content.
        #[serde(default)]
        body: String,
    },
    /// Reads the configuration again and applies it if it is valid.
    ConfigReload,
    /// The input devices, what each is set to and what it spans on the desktop
    /// ([`reply::InputDevices`](crate::reply::InputDevices)).
    InputDevices,
    /// The applications' global shortcuts and their keys
    /// ([`reply::Shortcuts`](crate::reply::Shortcuts)).
    ShortcutsList,
    /// The resource counts of kokeWM's census ([`reply::Census`](crate::reply::Census)).
    DebugCensus,
    /// Injects a GPU device loss, to exercise the device-loss recovery. Refused unless
    /// kokeWM was launched with `--debug-allow-gpu-lost` (m3-plan Z2).
    DebugGpuLost,
    /// The GPU time of each pass of every output's latest frames
    /// ([`reply::Frames`](crate::reply::Frames); m3-plan Z3).
    DebugFrames,
    /// Per-output VRR pacing diagnostics: limiter state and measured deadline error, LFC
    /// inferred/observed state and bounded repeat counters, flicker stability policy, and
    /// async interplay ([`reply::VrrDiagnostics`](crate::reply::VrrDiagnostics)).
    DebugVrr,
    /// The capture sessions now, with who captures what and their counts, never a title
    /// ([`reply::Captures`](crate::reply::Captures); m3-plan C4).
    DebugCapture,
    /// The surfaces of the mapped toplevels with the color kokeWM applies to each: its image
    /// description, color representation, buffer format and modifier, and whether it may
    /// bypass composition; never a title ([`reply::Surfaces`](crate::reply::Surfaces); m5b-plan
    /// 7.1 s10-mpv, 7.2 s10-yuv).
    DebugSurfaces,
    /// Turns the predictive start of the renders on or off until the configuration's
    /// `[scheduler] predictive` changes (an A/B of the scheduler; m5a-plan T2); answers with
    /// what it is then ([`reply::Scheduler`](crate::reply::Scheduler)).
    DebugSchedulerPredictive {
        /// On (`true`) or off.
        on: bool,
    },
    /// The mapped toplevels by their identifiers and app_ids, never their titles
    /// ([`reply::Toplevels`](crate::reply::Toplevels); m3-plan T1); with `focused`, the one
    /// with the focus alone (`not_found` when none has it).
    DebugToplevels {
        /// Only the toplevel with the focus.
        #[serde(default)]
        focused: bool,
    },
    /// The decorations of the mapped toplevels: their counts, and what each window shows
    /// ([`reply::Ui`](crate::reply::Ui); m6-plan 3 の 49); with `window` (an identifier of
    /// [`DebugToplevels`](Self::DebugToplevels)), that window alone with its decoration's
    /// text form (`not_found` for one that is not mapped). Never a title.
    DebugUi {
        /// The toplevel (`focused`: the one with the focus).
        #[serde(default)]
        window: Option<WindowSelector>,
        /// With `window`: the page of its text form that starts at a byte of a revision (left
        /// out: the first page of the revision it shows). The text form comes in pages of at
        /// most 128 KiB, cut at a character's boundary, so that every answer fits on a line;
        /// [`reply::UiWindow::text_next`](crate::reply::UiWindow::text_next) tells where the
        /// next one starts. A page of a revision the window no longer shows is `refused`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_page: Option<TextPage>,
    },
    /// kokeWM's version and the contract's ([`reply::Version`](crate::reply::Version)).
    Version,
    /// The heavy effects: their trial markers, whether each is proven, on trial or
    /// quarantined, and which the GPU time budget sent back to their defaults
    /// ([`reply::Effects`](crate::reply::Effects); m4-plan G7, G8).
    EffectsStatus,
    /// Takes `effect` (every effect, and every user shader, when absent) out of its quarantine
    /// and its budget's revert; answers with the status after it
    /// ([`reply::Effects`](crate::reply::Effects)).
    EffectsReset {
        /// The effect's name, such as `zap`.
        #[serde(default)]
        effect: Option<String>,
    },
    /// The mapped toplevels as a taskbar sees them: their identifiers (those of
    /// [`DebugToplevels`](Self::DebugToplevels)), app_ids, outputs and states, in the order
    /// they mapped, with where each one is and its workspace, never their titles
    /// ([`reply::ToplevelList`](crate::reply::ToplevelList); m6-plan I4).
    ToplevelList,
    /// Asks to activate toplevel `id` (restore it, show its group, raise and focus it) as a
    /// taskbar's activate does: the policy decides, as it decides a taskbar's request, and
    /// an activate while the session is locked waits for the unlock. The answer (`null`)
    /// tells that it was asked, not what the policy decided; `not_found` for an identifier
    /// of no mapped toplevel, or `focused` while none has the focus.
    ToplevelActivate {
        /// The toplevel.
        id: WindowSelector,
    },
    /// Asks to close toplevel `id` as a taskbar's close does (the policy decides, then its
    /// client is asked to close it); answered as
    /// [`ToplevelActivate`](Self::ToplevelActivate).
    ToplevelClose {
        /// The toplevel.
        id: WindowSelector,
    },
    /// Asks to maximize, minimize or fullscreen toplevel `id`, or to take it out of that
    /// state, as a taskbar does: the policy decides, as for
    /// [`ToplevelActivate`](Self::ToplevelActivate), and the answer (`null`) tells that it was
    /// asked. A change to the state the toplevel has asks nothing. Allowed, the restore of a
    /// minimized toplevel activates it, which waits for the unlock while the session is locked.
    ToplevelState {
        /// The toplevel.
        id: WindowSelector,
        /// The state.
        state: WindowState,
        /// On, off, or the other than it is.
        to: StateChange,
    },
    /// Puts the top left corner of toplevel `id`'s frame at (`x`, `y`) in the global logical
    /// space, or from the top left of `output`, as if the user had dropped it there: on another
    /// output it joins the workspace that output shows, at least 32 px of it stay on an output,
    /// and the policy is told. `not_found` for no such toplevel or output; `refused` for a
    /// maximized or fullscreen toplevel, one the user is moving or resizing, one just back
    /// from a mode it started in, whose client has not chosen its size, and while the session
    /// is locked; `bad_request` for a place that is no finite number.
    ToplevelMove {
        /// The toplevel.
        id: WindowSelector,
        /// The left edge of its frame.
        x: f64,
        /// The top edge of its frame.
        y: f64,
        /// The output's connector name `x` and `y` count from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
    },
    /// Gives toplevel `id`'s frame `width` by `height` logical pixels, within the limits its
    /// client set, its top left corner where it is; refused as
    /// [`ToplevelMove`](Self::ToplevelMove). The answer tells that the client was asked: the
    /// toplevel has the size once the client drew it, and the client may take another one.
    ToplevelResize {
        /// The toplevel.
        id: WindowSelector,
        /// The width of its frame, over 0.
        width: f64,
        /// The height of its frame, over 0.
        height: f64,
    },
    /// Sends toplevel `id`, with its parent and dialogs on the same output, to `workspace` (a
    /// group's identifier, as [`WorkspaceList`](Self::WorkspaceList) tells), to `output`, or to
    /// both; at least one is given. Without `output`, it is the workspace's own (one any output
    /// may show: the toplevel's); without `workspace`, the one `output` shows. On its own
    /// output the toplevel keeps its place, on another one its offset from the top left, inside
    /// the usable area; a maximized or fullscreen one fills that output. The workspace is not
    /// switched to. `not_found` for no such toplevel, workspace or output; `refused` for a
    /// workspace whose monitor is away or that is another output's, for a window too large to
    /// be on the other output at its own size, for one the user is moving or resizing, and
    /// while the session is locked.
    ToplevelSend {
        /// The toplevel.
        id: WindowSelector,
        /// The group's identifier.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<u32>,
        /// The output's connector name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
    },
    /// The workspaces as ext-workspace shows them: each group the policy declared, with the
    /// output it is a workspace of and whether that output shows it
    /// ([`reply::Workspaces`](crate::reply::Workspaces); m6-plan I4).
    WorkspaceList,
    /// Asks to show workspace `id` (a group's identifier, as
    /// [`WorkspaceList`](Self::WorkspaceList) tells) on its output, as a taskbar's activate
    /// and commit do: the policy decides, and a commit while the session is locked waits for
    /// the unlock. The answer (`null`) tells that it was asked; `not_found` for a group the
    /// policy did not declare, `refused` for a workspace of no output (its monitor is away,
    /// or any output may show it).
    WorkspaceActivate {
        /// The group's identifier.
        id: u32,
    },
    /// Every switchable share that runs (a share of the portal dialog's switchable item) shows
    /// window `id` from now on, as a share of it would. `not_found` for no such window and
    /// while no switchable share runs; `refused` while the session is locked, or where none can
    /// run. This and the other changes of a share answer `null`.
    ShareWindow {
        /// The window.
        id: WindowSelector,
    },
    /// Every switchable share that runs shows output `output` from now on: without one, the
    /// output with the window that has the focus, or the pointer's while none has it. Fails as
    /// [`ShareWindow`](Self::ShareWindow) does; `refused` for an output that is off.
    ShareOutput {
        /// The output's connector name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
    },
    /// Every switchable share that runs shows nothing (black) from now on, and goes on;
    /// `not_found` while none runs. The one change a locked session takes.
    ShareNothing,
    /// What each switchable share that runs shows
    /// ([`reply::SwitchableShares`](crate::reply::SwitchableShares)).
    ShareStatus,
    /// Ends the session as the exit binding pressed twice does; `refused` while the session is
    /// locked. The answer (`null`) comes before the session ends.
    SessionExit,
    /// A picture of `window` (the window with the focus when absent) drawn from its own
    /// layers, kokeWM's frame and, with `shadow`, its theme's shadow, on a transparent
    /// background. Answers a ticket at once
    /// ([`reply::ScreenshotTicket`](crate::reply::ScreenshotTicket)), whose shot
    /// [`ScreenshotStatus`](Self::ScreenshotStatus) follows; `not_found` for no such window;
    /// `refused` when it cannot be taken now: while the session is locked, with the spool
    /// full or unusable, with no output showing the window, with its frame past the window
    /// limit, with eight tickets live, or without a free random ticket.
    ScreenshotWindow {
        /// The toplevel's identifier (as [`DebugToplevels`](Self::DebugToplevels) tells).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        /// Draw the theme's shadow around the frame.
        shadow: bool,
    },
    /// The state of `ticket`'s shot
    /// ([`reply::ScreenshotStatus`](crate::reply::ScreenshotStatus)). A shot that failed after
    /// its ticket is this request's `failed` error. Once told written or failed, the ticket is
    /// gone (`not_found`), as it is 30 s after it was issued.
    ScreenshotStatus {
        /// The ticket [`ScreenshotWindow`](Self::ScreenshotWindow) answered.
        ticket: String,
    },
    /// Turns the connection into a stream of events of `events` (none or absent: every kind;
    /// m6-plan 3 の 42, 4.7): a snapshot of their state, then their changes, one line each,
    /// until the client goes away (see [`event`](crate::event)). There is no answer on
    /// success: the first line is the snapshot. A refusal is an error answer, and the
    /// connection stays one of requests.
    Subscribe {
        /// The kinds of events.
        #[serde(default)]
        events: Vec<EventKind>,
    },
}

/// Which page of a window's text form [`Request::DebugUi`] asks for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextPage {
    /// The revision whose text form it is (the one the first page told).
    pub revision: u64,
    /// The byte of the text form it starts at (a `text_next` of the page before).
    pub from: u64,
}

/// What [`Request::OutputTest`] changes of one output; what it leaves out stays as kokeWM
/// wants it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputTestChange {
    /// The output's connector name.
    pub output: String,
    /// Enabled (`true`) or turned off.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// The mode: of this size, with the refresh nearest `refresh_mhz` (within 0.5 Hz), or the
    /// fastest of the size without one.
    #[serde(default)]
    pub mode: Option<Mode>,
    /// HDR10 (`true`) or SDR.
    #[serde(default)]
    pub hdr: Option<bool>,
}

/// How an output's VRR runs (`outputs.toml`'s `vrr`). In JSON its name: `off`, `on-demand`
/// or `always`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VrrMode {
    /// Never.
    Off,
    /// While its content asks for it (a fullscreen window, a rule, a game).
    OnDemand,
    /// Always, but while the lock, an overview or a color switch forbids it.
    Always,
}

/// Flicker-mitigation stability policy for one VRR output (`off`, `clamp`, `hold-fixed`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlickerMitigationMode {
    /// Disabled (default).
    Off,
    /// Bounded slew-rate clamp on rapid frame-interval drops while keeping VRR active.
    Clamp,
    /// Temporarily request fixed refresh when instability persists (only without a modeset).
    HoldFixed,
}

/// The outputs a request acts on: one by its connector name, or all of them. In JSON a
/// string: the name, or `*` for all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum OutputSelector {
    /// Every output.
    All,
    /// The output of this connector name.
    Named(String),
}

/// The name that selects every output.
const ALL: &str = "*";

impl From<String> for OutputSelector {
    fn from(name: String) -> Self {
        if name == ALL {
            Self::All
        } else {
            Self::Named(name)
        }
    }
}

impl From<OutputSelector> for String {
    fn from(selector: OutputSelector) -> Self {
        match selector {
            OutputSelector::All => ALL.into(),
            OutputSelector::Named(name) => name,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        FlickerMitigationMode, OutputSelector, OutputTestChange, Request, TextPage, VrrMode,
    };
    use crate::event::EventKind;
    use crate::reply::Mode;
    use crate::window::{StateChange, WindowSelector, WindowState};

    /// The JSON of each request, as clients write it (the documented shapes).
    fn table() -> Vec<(Request, serde_json::Value)> {
        vec![
            (Request::Outputs, json!({"request": "outputs"})),
            (
                Request::OutputScale {
                    output: "DP-2".into(),
                    scale: 1.5,
                    save: true,
                },
                json!({"request": "output_scale", "output": "DP-2", "scale": 1.5, "save": true}),
            ),
            (
                Request::OutputHdr {
                    output: "DP-2".into(),
                    on: true,
                    sdr_white: Some(203.0),
                    peak: Some(600.0),
                    min: Some(0.0),
                    save: false,
                },
                json!({"request": "output_hdr", "output": "DP-2", "on": true,
                       "sdr_white": 203.0, "peak": 600.0, "min": 0.0, "save": false}),
            ),
            (
                Request::OutputHdrToggle {
                    output: "DP-2".into(),
                    sdr_white: None,
                    peak: None,
                    min: None,
                    save: true,
                },
                json!({"request": "output_hdr_toggle", "output": "DP-2", "sdr_white": null,
                       "peak": null, "min": null, "save": true}),
            ),
            (
                Request::OutputColor {
                    output: "DP-2".into(),
                },
                json!({"request": "output_color", "output": "DP-2"}),
            ),
            (
                Request::OutputPower {
                    output: OutputSelector::All,
                    on: false,
                },
                json!({"request": "output_power", "output": "*", "on": false}),
            ),
            (
                Request::OutputPower {
                    output: OutputSelector::Named("HDMI-A-2".into()),
                    on: true,
                },
                json!({"request": "output_power", "output": "HDMI-A-2", "on": true}),
            ),
            (Request::OutputStatus, json!({"request": "output_status"})),
            (Request::InputDevices, json!({"request": "input_devices"})),
            (Request::ShortcutsList, json!({"request": "shortcuts_list"})),
            (
                Request::OutputVrr {
                    output: "DP-2".into(),
                    mode: VrrMode::OnDemand,
                    save: true,
                },
                json!({"request": "output_vrr", "output": "DP-2", "mode": "on-demand",
                       "save": true}),
            ),
            (
                Request::OutputVrr {
                    output: "DP-2".into(),
                    mode: VrrMode::Always,
                    save: false,
                },
                json!({"request": "output_vrr", "output": "DP-2", "mode": "always",
                       "save": false}),
            ),
            (
                Request::OutputVrrPacing {
                    output: "DP-2".into(),
                    limiter: Some(true),
                    max_fps: Some(141.0),
                    headroom_hz: Some(3.0),
                    lfc_compensation: Some(true),
                    flicker: Some(FlickerMitigationMode::Clamp),
                    save: true,
                },
                json!({"request": "output_vrr_pacing", "output": "DP-2", "limiter": true,
                       "max_fps": 141.0, "headroom_hz": 3.0, "lfc_compensation": true,
                       "flicker": "clamp", "save": true}),
            ),
            (
                Request::OutputMirror {
                    output: "HDMI-A-1".into(),
                    source: Some("DP-2".into()),
                    save: true,
                },
                json!({"request": "output_mirror", "output": "HDMI-A-1", "source": "DP-2",
                       "save": true}),
            ),
            (
                Request::OutputMirror {
                    output: "HDMI-A-1".into(),
                    source: None,
                    save: false,
                },
                json!({"request": "output_mirror", "output": "HDMI-A-1", "source": null,
                       "save": false}),
            ),
            (
                Request::OutputTest {
                    changes: vec![
                        OutputTestChange {
                            output: "DP-2".into(),
                            enabled: None,
                            mode: Some(Mode {
                                width: 3840,
                                height: 2160,
                                refresh_mhz: Some(144_000),
                            }),
                            hdr: Some(true),
                        },
                        OutputTestChange {
                            output: "DP-4".into(),
                            enabled: Some(false),
                            mode: None,
                            hdr: None,
                        },
                    ],
                },
                json!({"request": "output_test", "changes": [
                    {"output": "DP-2", "enabled": null,
                     "mode": {"width": 3840, "height": 2160, "refresh_mhz": 144000},
                     "hdr": true},
                    {"output": "DP-4", "enabled": false, "mode": null, "hdr": null},
                ]}),
            ),
            (
                Request::OutputTest { changes: vec![] },
                json!({"request": "output_test", "changes": []}),
            ),
            (Request::ImeRestart, json!({"request": "ime_restart"})),
            (Request::PolicyRestart, json!({"request": "policy_restart"})),
            (
                Request::PolicyMessage {
                    name: "volume".into(),
                    body: "42".into(),
                },
                json!({"request": "policy_message", "name": "volume", "body": "42"}),
            ),
            (Request::ConfigReload, json!({"request": "config_reload"})),
            (Request::DebugCensus, json!({"request": "debug_census"})),
            (Request::DebugGpuLost, json!({"request": "debug_gpu_lost"})),
            (Request::DebugFrames, json!({"request": "debug_frames"})),
            (Request::DebugVrr, json!({"request": "debug_vrr"})),
            (Request::DebugCapture, json!({"request": "debug_capture"})),
            (Request::DebugSurfaces, json!({"request": "debug_surfaces"})),
            (
                Request::DebugSchedulerPredictive { on: false },
                json!({"request": "debug_scheduler_predictive", "on": false}),
            ),
            (
                Request::DebugToplevels { focused: false },
                json!({"request": "debug_toplevels", "focused": false}),
            ),
            (
                Request::DebugToplevels { focused: true },
                json!({"request": "debug_toplevels", "focused": true}),
            ),
            (
                Request::DebugUi {
                    window: None,
                    text_page: None,
                },
                json!({"request": "debug_ui", "window": null}),
            ),
            (
                Request::DebugUi {
                    window: Some("6e3f".into()),
                    text_page: None,
                },
                json!({"request": "debug_ui", "window": "6e3f"}),
            ),
            (
                Request::DebugUi {
                    window: Some("6e3f".into()),
                    text_page: Some(TextPage {
                        revision: 12,
                        from: 131_072,
                    }),
                },
                json!({"request": "debug_ui", "window": "6e3f",
                       "text_page": {"revision": 12, "from": 131072}}),
            ),
            (Request::ToplevelList, json!({"request": "toplevel_list"})),
            (
                Request::ToplevelActivate { id: "6e3f".into() },
                json!({"request": "toplevel_activate", "id": "6e3f"}),
            ),
            (
                Request::ToplevelClose { id: "6e3f".into() },
                json!({"request": "toplevel_close", "id": "6e3f"}),
            ),
            (
                Request::ToplevelActivate {
                    id: WindowSelector::Focused,
                },
                json!({"request": "toplevel_activate", "id": "focused"}),
            ),
            (
                Request::ToplevelState {
                    id: "6e3f".into(),
                    state: WindowState::Fullscreen,
                    to: StateChange::Toggle,
                },
                json!({"request": "toplevel_state", "id": "6e3f", "state": "fullscreen",
                    "to": "toggle"}),
            ),
            (
                Request::ToplevelMove {
                    id: "6e3f".into(),
                    x: -10.5,
                    y: 20.0,
                    output: None,
                },
                json!({"request": "toplevel_move", "id": "6e3f", "x": -10.5, "y": 20.0}),
            ),
            (
                Request::ToplevelMove {
                    id: "6e3f".into(),
                    x: 0.0,
                    y: 20.0,
                    output: Some("DP-2".into()),
                },
                json!({"request": "toplevel_move", "id": "6e3f", "x": 0.0, "y": 20.0,
                    "output": "DP-2"}),
            ),
            (
                Request::ToplevelResize {
                    id: WindowSelector::Focused,
                    width: 800.0,
                    height: 600.0,
                },
                json!({"request": "toplevel_resize", "id": "focused", "width": 800.0,
                    "height": 600.0}),
            ),
            (
                Request::ToplevelSend {
                    id: "6e3f".into(),
                    workspace: Some(2),
                    output: None,
                },
                json!({"request": "toplevel_send", "id": "6e3f", "workspace": 2}),
            ),
            (
                Request::ToplevelSend {
                    id: "6e3f".into(),
                    workspace: None,
                    output: Some("DP-4".into()),
                },
                json!({"request": "toplevel_send", "id": "6e3f", "output": "DP-4"}),
            ),
            (
                Request::ShareWindow {
                    id: WindowSelector::Focused,
                },
                json!({"request": "share_window", "id": "focused"}),
            ),
            (
                Request::ShareOutput {
                    output: Some("DP-2".into()),
                },
                json!({"request": "share_output", "output": "DP-2"}),
            ),
            (
                Request::ShareOutput { output: None },
                json!({"request": "share_output"}),
            ),
            (Request::ShareNothing, json!({"request": "share_nothing"})),
            (Request::ShareStatus, json!({"request": "share_status"})),
            (Request::SessionExit, json!({"request": "session_exit"})),
            (Request::WorkspaceList, json!({"request": "workspace_list"})),
            (
                Request::WorkspaceActivate { id: 2 },
                json!({"request": "workspace_activate", "id": 2}),
            ),
            (
                Request::ScreenshotWindow {
                    window: None,
                    shadow: true,
                },
                json!({"request": "screenshot_window", "shadow": true}),
            ),
            (
                Request::ScreenshotWindow {
                    window: Some("0000002a.7".into()),
                    shadow: true,
                },
                json!({"request": "screenshot_window", "window": "0000002a.7", "shadow": true}),
            ),
            (
                Request::ScreenshotWindow {
                    window: None,
                    shadow: false,
                },
                json!({"request": "screenshot_window", "shadow": false}),
            ),
            (
                Request::ScreenshotStatus {
                    ticket: "shot-00000000deadbeef".into(),
                },
                json!({"request": "screenshot_status", "ticket": "shot-00000000deadbeef"}),
            ),
            (Request::Version, json!({"request": "version"})),
            (Request::EffectsStatus, json!({"request": "effects_status"})),
            (
                Request::EffectsReset {
                    effect: Some("zap".into()),
                },
                json!({"request": "effects_reset", "effect": "zap"}),
            ),
            (
                Request::EffectsReset { effect: None },
                json!({"request": "effects_reset", "effect": null}),
            ),
            (
                Request::Subscribe {
                    events: EventKind::ALL.to_vec(),
                },
                json!({"request": "subscribe", "events": ["outputs", "toplevels", "focus",
                    "groups", "capture", "policy", "config", "effects"]}),
            ),
            (
                Request::Subscribe {
                    events: vec![EventKind::Capture],
                },
                json!({"request": "subscribe", "events": ["capture"]}),
            ),
        ]
    }

    #[test]
    fn every_request_has_its_documented_json() {
        for (request, value) in table() {
            assert_eq!(
                serde_json::to_value(&request).unwrap(),
                value,
                "{request:?}"
            );
            assert_eq!(serde_json::from_value::<Request>(value).unwrap(), request);
        }
    }

    #[test]
    fn save_and_sdr_white_may_be_left_out() {
        let scale = json!({"request": "output_scale", "output": "DP-2", "scale": 2.0});
        assert_eq!(
            serde_json::from_value::<Request>(scale).unwrap(),
            Request::OutputScale {
                output: "DP-2".into(),
                scale: 2.0,
                save: false
            }
        );
        let hdr = json!({"request": "output_hdr", "output": "DP-2", "on": false});
        assert_eq!(
            serde_json::from_value::<Request>(hdr).unwrap(),
            Request::OutputHdr {
                output: "DP-2".into(),
                on: false,
                sdr_white: None,
                peak: None,
                min: None,
                save: false
            }
        );
    }

    #[test]
    fn the_source_and_save_of_a_mirror_may_be_left_out() {
        let mirror = |source: Option<&str>| Request::OutputMirror {
            output: "HDMI-A-1".into(),
            source: source.map(Into::into),
            save: false,
        };
        for (value, request) in [
            (
                json!({"request": "output_mirror", "output": "HDMI-A-1", "source": "DP-2"}),
                mirror(Some("DP-2")),
            ),
            (
                json!({"request": "output_mirror", "output": "HDMI-A-1"}),
                mirror(None),
            ),
        ] {
            assert_eq!(serde_json::from_value::<Request>(value).unwrap(), request);
        }
    }

    #[test]
    fn the_effect_of_a_reset_may_be_left_out() {
        assert_eq!(
            serde_json::from_value::<Request>(json!({"request": "effects_reset"})).unwrap(),
            Request::EffectsReset { effect: None }
        );
    }

    #[test]
    fn the_events_of_a_subscription_may_be_left_out() {
        assert_eq!(
            serde_json::from_value::<Request>(json!({"request": "subscribe"})).unwrap(),
            Request::Subscribe { events: vec![] }
        );
    }

    #[test]
    fn the_window_of_debug_ui_may_be_left_out() {
        assert_eq!(
            serde_json::from_value::<Request>(json!({"request": "debug_ui"})).unwrap(),
            Request::DebugUi {
                window: None,
                text_page: None
            }
        );
    }

    /// Judgment-log 149.6: a shot of the focused window names none, and is written without it.
    #[test]
    fn the_window_of_a_screenshot_may_be_left_out() {
        let focused = json!({"request": "screenshot_window", "shadow": true});
        let request = serde_json::from_value::<Request>(focused.clone()).unwrap();
        assert_eq!(
            request,
            Request::ScreenshotWindow {
                window: None,
                shadow: true
            }
        );
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            focused,
            "written without it"
        );
    }

    #[test]
    fn focused_may_be_left_out() {
        assert_eq!(
            serde_json::from_value::<Request>(json!({"request": "debug_toplevels"})).unwrap(),
            Request::DebugToplevels { focused: false }
        );
    }

    #[test]
    fn a_message_may_have_no_body() {
        assert_eq!(
            serde_json::from_value::<Request>(json!({"request": "policy_message", "name": "mute"}))
                .unwrap(),
            Request::PolicyMessage {
                name: "mute".into(),
                body: String::new(),
            }
        );
    }

    #[test]
    fn unknown_requests_and_missing_fields_are_refused() {
        for value in [
            json!({"request": "reboot"}),
            json!({"request": "output_scale", "output": "DP-2"}),
            json!({"request": "output_vrr", "output": "DP-2", "mode": "sometimes"}),
            json!({"request": "output_mirror", "source": "DP-2"}),
            json!({"request": "policy_message", "body": "42"}),
            json!({"request": "subscribe", "events": ["weather"]}),
            json!({"request": "toplevel_activate"}),
            json!({"request": "toplevel_state", "id": "6e3f", "state": "maximized"}),
            json!({"request": "toplevel_state", "id": "6e3f", "state": "hidden", "to": "on"}),
            json!({"request": "toplevel_move", "id": "6e3f", "x": 0.0}),
            json!({"request": "toplevel_resize", "id": "6e3f", "width": 800.0}),
            json!({"request": "toplevel_send", "workspace": 2}),
            json!({"request": "workspace_activate", "id": "2"}),
            json!({"request": "screenshot_window"}),
            json!({"request": "screenshot_window", "window": "0000002a.7"}),
            json!({"request": "screenshot_status"}),
            json!({"output": "DP-2"}),
            json!("version"),
        ] {
            assert!(
                serde_json::from_value::<Request>(value.clone()).is_err(),
                "{value}"
            );
        }
    }
}
