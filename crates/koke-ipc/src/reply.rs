// SPDX-License-Identifier: GPL-3.0-or-later
//! The payloads of kokeWM's successful answers: the documented JSON of each request that
//! has one. kokeWM may add fields; a reader ignores those it does not know.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{IpcError, Value};

mod input_devices;
mod shortcuts;

pub use input_devices::{InputDevice, InputDevices, InputMapping, InputSetting, InputSwitch};
pub use shortcuts::{Shortcut, ShortcutApp, Shortcuts};

/// The payload of [`Request::Version`](crate::Request::Version).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// kokeWM's version, such as `0.1.0`.
    pub compositor: String,
    /// The contract kokeWM speaks ([`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION) of its build).
    pub protocol: u32,
}

/// The payload of [`Request::DebugCensus`](crate::Request::DebugCensus): every kind of
/// resource with live ones, in name order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Census {
    /// The kinds with live resources.
    pub kinds: Vec<CensusKind>,
}

/// The live resources of one kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CensusKind {
    /// The kind's name, such as `surfaces`.
    pub name: String,
    /// How many are live.
    pub count: u64,
    /// The bytes they hold, where counted.
    pub bytes: u64,
}

/// The payload of [`Request::DebugToplevels`](crate::Request::DebugToplevels): the mapped
/// toplevels in the order they mapped (or the focused one alone). Titles are never given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Toplevels {
    /// The toplevels.
    pub toplevels: Vec<Toplevel>,
}

/// One mapped toplevel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Toplevel {
    /// Its identifier: the one ext-foreign-toplevel-list tells (`grim -T` takes it). It is
    /// never used again, not even by the same window mapped again.
    pub id: String,
    /// Its app_id (empty if its client set none).
    pub app_id: String,
    /// What its client says it shows (wp_content_type_v1): `none`, `photo`, `video` or
    /// `game`. Absent (an older kokeWM): `none`.
    #[serde(default = "no_content_type")]
    pub content_type: String,
}

fn no_content_type() -> String {
    "none".into()
}

/// The payload of [`Request::ToplevelList`](crate::Request::ToplevelList): the mapped
/// toplevels in the order they mapped, as a subscriber's `toplevels` tells them (m6-plan I4),
/// with where they are. Titles are never given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToplevelList {
    /// The toplevels.
    pub toplevels: Vec<ListedToplevel>,
}

/// One toplevel of a [`ToplevelList`]: the fields of a subscriber's, and where it is (which
/// no event tells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListedToplevel {
    /// Its identifier, app_id, output and states.
    #[serde(flatten)]
    pub info: crate::event::ToplevelInfo,
    /// Its frame (its decoration included, its shadow not), where it is or, minimized or in a
    /// workspace not shown, would be; what `toplevel_move` and `toplevel_resize` take. Absent
    /// (an older kokeWM) or `null`: not known.
    #[serde(default)]
    pub geometry: Option<Geometry>,
    /// The identifier of the workspace it is in; `null` for none (the policy declared no
    /// groups), and absent from an older kokeWM.
    #[serde(default)]
    pub workspace: Option<u32>,
}

/// A rectangle in the global logical space, in logical pixels (not always whole).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Geometry {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

/// The payload of [`Request::WorkspaceList`](crate::Request::WorkspaceList): every group the
/// policy declared, in its order, as ext-workspace shows it (m6-plan I4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspaces {
    /// The workspaces.
    pub workspaces: Vec<Workspace>,
}

/// One workspace: a group the policy declared.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    /// The group's identifier (what `workspace_activate` takes).
    pub id: u32,
    /// Its name: the group's, or `COLUMN,ROW` of its cell (from 1), or its identifier.
    pub name: String,
    /// The output whose workspace it is; `null` for one of no output (its monitor is away, or
    /// any output may show it), which cannot be activated.
    pub output: Option<String>,
    /// Its cell, `[column, row]` from 0, while every workspace of its output has one of its
    /// own; else `null`.
    pub coordinates: Option<[u32; 2]>,
    /// Whether its output shows it.
    pub active: bool,
}

/// The payload of [`Request::ShareStatus`](crate::Request::ShareStatus): what each switchable
/// share that runs shows, the oldest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchableShares {
    /// The shares.
    pub shares: Vec<SwitchableShare>,
}

/// What a switchable share shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchableShare {
    /// Black.
    Nothing,
    /// The window of this identifier.
    Window(String),
    /// The output of this connector name.
    Output(String),
}

/// The payload of [`Request::Outputs`](crate::Request::Outputs): the outputs that show
/// windows, in the order kokeWM added them, and those that mirror another one instead.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outputs {
    /// The outputs.
    pub outputs: Vec<Output>,
    /// The outputs that mirror another one, none of them among `outputs`. Absent (an older
    /// kokeWM): none.
    #[serde(default)]
    pub mirrors: Vec<Mirror>,
}

/// One output as kokeWM shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Output {
    /// The connector name, such as `DP-2`.
    pub name: String,
    /// The monitor's maker, as its EDID names it (empty if unknown).
    pub make: String,
    /// The monitor's model (empty if unknown).
    pub model: String,
    /// The monitor's serial number (empty if unknown).
    pub serial: String,
    /// The mode it is driven at.
    pub mode: Mode,
    /// The scale, such as 1.5.
    pub scale: f64,
    /// The transform: `normal`, `90`, `180`, `270`, `flipped`, `flipped-90`, `flipped-180`
    /// or `flipped-270` (rotations counter-clockwise).
    pub transform: String,
    /// The left edge in the global logical space.
    pub x: i32,
    /// The top edge in the global logical space.
    pub y: i32,
    /// The logical width (the mode's width over the scale, after the transform).
    pub width: i32,
    /// The logical height.
    pub height: i32,
    /// Whether it shows HDR10 (false: SDR); during a switch, the color it switches to.
    /// Absent (an older kokeWM): SDR.
    #[serde(default)]
    pub hdr: bool,
    /// The luminance SDR content is shown at in HDR, in cd/m²; `null` in SDR.
    #[serde(default)]
    pub sdr_white: Option<f64>,
    /// Whether it is a virtual one: it has no monitor, and is there to be shared. Absent (an
    /// older kokeWM): false.
    #[serde(rename = "virtual", default)]
    pub is_virtual: bool,
}

/// One output that shows the image of another. It is no part of the desktop: it has no
/// windows, position or scale.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mirror {
    /// The connector name, such as `HDMI-A-1`.
    pub name: String,
    /// The monitor's maker, as its EDID names it (empty if unknown).
    pub make: String,
    /// The monitor's model (empty if unknown).
    pub model: String,
    /// The monitor's serial number (empty if unknown).
    pub serial: String,
    /// The mode it is driven at.
    pub mode: Mode,
    /// The transform, as in [`Output::transform`].
    pub transform: String,
    /// Whether it shows HDR10 (false: SDR); during a switch, the color it switches to.
    pub hdr: bool,
    /// The connector name of the output it mirrors; `null` while that is unplugged or turned
    /// off and it shows black.
    pub source: Option<String>,
}

/// The payload of [`Request::OutputColor`](crate::Request::OutputColor): the image
/// description of color-management-v1 an output is advertised with, the color its screen
/// shows (once a new color's first frame was shown). Luminances are in cd/m², chromaticities
/// CIE 1931 xy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputColor {
    /// The connector name, such as `DP-2`.
    pub name: String,
    /// The transfer function, as the protocol names it: `gamma22` or `st2084_pq`.
    pub tf: String,
    /// The primaries, by the protocol's name if they have one (`srgb`, `bt2020`).
    pub primaries_named: Option<String>,
    /// The primaries' red, green, blue and white.
    pub primaries: Chromaticities,
    /// The luminance of the signal: its minimum, its maximum and its reference white.
    pub luminance: SignalLuminance,
    /// The display's primaries (from its EDID, or the color's own).
    pub target_primaries: Chromaticities,
    /// The display's minimum and maximum luminance.
    pub target_luminance: TargetLuminance,
    /// The brightest light of the content the output takes, if stated.
    pub target_max_cll: Option<f64>,
    /// The brightest frame average, if stated.
    pub target_max_fall: Option<f64>,
}

/// The chromaticities of red, green, blue and white, each an `[x, y]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chromaticities {
    /// Red.
    pub red: [f64; 2],
    /// Green.
    pub green: [f64; 2],
    /// Blue.
    pub blue: [f64; 2],
    /// White.
    pub white: [f64; 2],
}

/// A signal's luminance, in cd/m².
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignalLuminance {
    /// The luminance of the signal's black.
    pub min: f64,
    /// The luminance of the signal's largest value.
    pub max: f64,
    /// The luminance of its reference white.
    pub reference: f64,
}

/// A display's luminance range, in cd/m².
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TargetLuminance {
    /// The minimum.
    pub min: f64,
    /// The maximum.
    pub max: f64,
}

/// The payload of [`Request::OutputStatus`](crate::Request::OutputStatus): what `outputs`
/// does not tell of each output, in the order kokeWM added them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputStatuses {
    /// The outputs.
    pub outputs: Vec<OutputStatus>,
    /// The client formats (dmabuf format and modifier pairs of the device kokeWM renders
    /// with) that are not advertised because their start-up check did not finish in time:
    /// unchecked, the GPU being busy then. Empty when every check finished.
    #[serde(default)]
    pub unchecked_client_formats: Vec<ClientFormatPair>,
}

/// A client format: a DRM format and modifier.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientFormatPair {
    /// The DRM format's four characters, such as `XR30`.
    pub format: String,
    /// The DRM format modifier.
    pub modifier: u64,
}

/// One output's status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputStatus {
    /// The connector name, such as `DP-2`.
    pub name: String,
    /// Its VRR.
    pub vrr: VrrStatus,
}

/// An output's VRR (variable refresh rate).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrrStatus {
    /// The mode asked of it: `off`, `on-demand` or `always`.
    pub mode: String,
    /// Why it never runs at a variable refresh, if it cannot (such as `not vrr_capable`);
    /// the fields after it then tell nothing.
    pub unsupported: Option<String>,
    /// Its range and where it was read, such as `48-160 Hz from edid-1.4`.
    pub range: Option<String>,
    /// VRR is wanted of it now.
    pub wanted: bool,
    /// Whether its screen runs at a variable refresh (as its last flip set it); `null` before
    /// its first flip.
    pub applied: Option<bool>,
    /// Why VRR is wanted, while it is: `fullscreen`, `rule-on`, `game` or `always`.
    pub engaged: Option<String>,
    /// Its monitor switches VRR only with a modeset: it runs as `always`.
    pub needs_modeset: bool,
}

/// The payload of [`Request::DebugVrr`](crate::Request::DebugVrr): per-output VRR tuning
/// and diagnostics (limiter, LFC inferred vs observed state, flicker stability policy,
/// async interplay, and separate fresh vs repeat counters). General frame latency lives in
/// [`Frames`]; photon latency is intentionally omitted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrrDiagnostics {
    /// The driven outputs, in the order kokeWM added them.
    pub outputs: Vec<OutputVrrDiagnostics>,
}

/// Dedicated VRR tuning and diagnostics for one driven output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputVrrDiagnostics {
    /// The connector name, such as `DP-2`.
    pub name: String,
    /// Whether VRR is currently applied on the CRTC.
    pub vrr_applied: bool,
    /// Effective VRR range `[min_mhz, max_mhz]` when VRR-capable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vrr_range_mhz: Option<[u32; 2]>,
    /// Whether the display can toggle VRR without a modeset (`None` if unknown/unsupported).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toggle_without_modeset: Option<bool>,
    /// Whether pacing predicts an immediate presentation for this output.
    pub async_active: bool,
    /// Last successful non-repeat queue and totals, absent before the first or on older servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub async_submission: Option<AsyncSubmission>,
    /// VRR-aware FPS limiter diagnostics.
    pub limiter: VrrLimiterDiagnostics,
    /// LFC state diagnostics (inferred vs observed) and opt-in software compensation.
    pub lfc: VrrLfcDiagnostics,
    /// VRR flicker-mitigation stability policy diagnostics.
    pub stability: VrrStabilityDiagnostics,
    /// Explicitly labeled estimated cadence derived from recent fresh/flip intervals.
    pub estimated_cadence: EstimatedVrrCadence,
    /// Separate counters for fresh scene frames, direct scanout, repeats, and idle wakeups.
    pub counters: VrrPacingCounters,
}

/// Async decisions for the last queued frame and totals over this output presenter's lifetime.
/// Only successful, non-repeat submissions count, at both fixed and variable refresh.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsyncSubmission {
    /// Output-local frame number, as in `debug frames`.
    pub frame: u64,
    /// Whether the pre-draw policy allowed an immediate flip.
    pub armed_async: bool,
    /// Whether the presenter requested an async flip from Smithay.
    pub requested_async: bool,
    /// Whether KMS accepted PAGE_FLIP_ASYNC. This does not imply visible tearing.
    pub async_flip: bool,
    /// Why the last flip was synchronous, or `accepted` for an async flip. New values may appear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Total requests to Smithay, including synchronous fallbacks.
    pub requested: u64,
    /// Total async flips accepted by KMS.
    pub accepted: u64,
}

/// VRR-aware FPS limiter status and measured deadline-error metrics.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrrLimiterDiagnostics {
    /// Opt-in limiter enabled on this output.
    pub enabled: bool,
    /// Whether the limiter is actively holding recent frames.
    pub active: bool,
    /// Effective FPS cap in millihertz when enabled and valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_cap_mhz: Option<u32>,
    /// Configured refresh headroom below effective VRR max, in millihertz.
    pub headroom_mhz: u32,
    /// Why the limiter is inactive, if it is (`disabled`, `vrr_not_applied`, `no_range`,
    /// `async_bypass`, `invalid_cap`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inactive_reason: Option<String>,
    /// Total times a render was deferred to a per-output limiter deadline.
    pub holds: u64,
    /// Measured timer wakeup error (`actual - scheduled`) for limiter deadlines.
    pub deadline_error: DeadlineErrorMetrics,
}

/// Measured limiter timer wakeup error (`actual - scheduled`) with origin, unit, and clock
/// domain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadlineErrorMetrics {
    /// Always `"measured"`.
    pub kind: String,
    /// Sample origin (`"limiter_deadline_error"`).
    pub origin: String,
    /// Unit (`"ns"`).
    pub unit: String,
    /// Clock domain (`"CLOCK_MONOTONIC"`).
    pub clock_domain: String,
    /// Total samples measured.
    pub samples: u64,
    /// Most recent signed error in nanoseconds (`> 0` late, `< 0` early).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ns: Option<i64>,
    /// Minimum signed error across the sliding window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_ns: Option<i64>,
    /// Maximum signed error across the sliding window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ns: Option<i64>,
    /// 95th percentile of absolute error across the sliding window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p95_abs_ns: Option<u64>,
    /// Count of late wakeups (`> 0`).
    pub late_samples: u64,
    /// Count of early wakeups (`< 0`).
    pub early_samples: u64,
}

/// LFC state diagnostics (distinguishing inferred vs observed) and opt-in software
/// compensation status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrrLfcDiagnostics {
    /// Whether opt-in software repeat compensation is enabled on this output.
    pub compensation_enabled: bool,
    /// Whether LFC is currently active.
    pub active: bool,
    /// `"none"`, `"inferred"`, or `"observed"`.
    pub evidence: String,
    /// Diagnostic reason (`vrr_off`, `no_range`, `idle`, `in_range`, `below_min_hz_inferred`,
    /// `software_repeat_observed`,
    /// `driver_duplication_guarded`, `async_suppressed`).
    pub reason: String,
    /// Estimated frame repetition multiplier (`1` when inactive).
    pub multiplier: u8,
    /// Whether the driver duplication guard is suppressing software repeats.
    pub driver_guarded: bool,
}

/// VRR flicker-mitigation stability policy diagnostics.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrrStabilityDiagnostics {
    /// Configured mode: `off`, `clamp`, or `hold-fixed`.
    pub mode: String,
    /// Whether mitigation is currently engaged.
    pub active: bool,
    /// Diagnostic reason (`disabled`, `stable`, `interval_swing`, `boundary_oscillation`,
    /// `modeset_blocked`).
    pub reason: String,
    /// Cumulative number of times mitigation engaged.
    pub activations: u64,
    /// Active slew-clamped minimum frame interval in nanoseconds (`clamp` mode only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clamped_interval_ns: Option<u64>,
    /// Whether `hold-fixed` is currently requesting fixed refresh (never with a modeset).
    pub suppress_vrr: bool,
}

/// Explicitly labeled estimated cadence derived from recent fresh scene and flip intervals.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstimatedVrrCadence {
    /// Always `"estimated"`.
    pub kind: String,
    /// Unit (`"mHz"`).
    pub unit: String,
    /// Estimated fresh scene cadence (composited + direct scanout; excludes software repeats).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh_scene_fps_mhz: Option<u32>,
    /// Estimated flip completion cadence (includes software repeats).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_fps_mhz: Option<u32>,
}

/// Separate cumulative counters ensuring software repeats never inflate fresh-frame counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrrPacingCounters {
    /// Actual new scene frames submitted (composited + direct scanout; never software repeats).
    pub fresh_frames: u64,
    /// Subset of `fresh_frames` scanned out directly on the primary plane.
    pub direct_scanout_fresh_frames: u64,
    /// Software repeat flips scheduled.
    pub repeat_flips_scheduled: u64,
    /// Software repeat flips completed.
    pub repeat_flips_completed: u64,
    /// Software repeat flips cancelled before completion.
    pub repeat_flips_cancelled: u64,
    /// Software repeat scheduling attempts suppressed by the driver duplication guard.
    pub driver_guard_suppressions: u64,
    /// Event-loop wakeups observed while this output was idle with no pending work.
    pub idle_wakeups: u64,
}

/// The payload of [`Request::OutputTest`](crate::Request::OutputTest) when the configuration
/// passes its TEST: each output it lights, in the order kokeWM would light them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestedOutputs {
    /// The outputs.
    pub outputs: Vec<TestedOutput>,
}

/// One output a TESTed configuration lights, as it would start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestedOutput {
    /// The connector name, such as `DP-2`.
    pub name: String,
    /// Its mode.
    pub mode: Mode,
    /// It starts in HDR10.
    pub hdr: bool,
    /// The fourcc of the first buffer it would scan out, such as `XR24`.
    pub format: String,
    /// That buffer's DRM format modifier.
    pub modifier: u64,
}

/// A display mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    /// The width in pixels.
    pub width: i32,
    /// The height in pixels.
    pub height: i32,
    /// The refresh rate in mHz, if known.
    pub refresh_mhz: Option<u32>,
}

/// The payload of [`Request::DebugFrames`](crate::Request::DebugFrames): the GPU time of
/// each pass of every output's latest frames (m3-plan Z3), the outputs in the order kokeWM
/// added them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frames {
    /// The outputs.
    pub outputs: Vec<OutputFrames>,
    /// The effects the GPU time budget sent back to their defaults this session (m4-plan
    /// G7). Absent (an older kokeWM): none.
    #[serde(default)]
    pub reverted: Vec<RevertedEffect>,
}

/// An effect the GPU time budget sent back to its default (m4-plan G7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevertedEffect {
    /// The effect's name, such as `expo`.
    pub name: String,
    /// The kind of pass whose budget it overran: `snapshot`, `layer`, `mip-gen` or `post`.
    pub pass: String,
}

/// The latest frames of one output, oldest first (about a second's).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputFrames {
    /// The output's connector name.
    pub name: String,
    /// The frames.
    pub frames: Vec<FrameTime>,
    /// How often the output was asked to draw and what its attempts ended in (judgment-log
    /// 146.3). Absent from a kokeWM that does not count them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<OutputCounts>,
}

/// What one output was asked and what its present attempts ended in, counted since its
/// backend adopted it: cumulative, so two readings of the same `output_id` in one kokeWM run,
/// subtracted, tell what came between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputCounts {
    /// The output's number in this kokeWM run, never reused: an output unplugged and plugged
    /// again comes back under a new number, its counts started anew.
    pub output_id: u32,
    /// The loop iterations that handed out their redraw requests while the output was driven.
    pub iterations: u64,
    /// What those iterations asked of the output.
    pub asks: Asks,
    /// The output's present attempts by what they ended in.
    pub attempts: Attempts,
    /// The `wl_output` objects clients hold of the output now (not cumulative).
    pub wl_outputs: u64,
}

/// The iterations that asked an output for a frame, by what asked: `damaged` counts those with
/// damage, and each cause those it damaged (an iteration once per cause present, so the causes
/// may sum to more than `damaged`). A count an answer leaves out reads as 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Asks {
    /// The iterations whose requests carried damage.
    pub damaged: u64,
    /// Damage by a client's commit.
    pub commit: u64,
    /// Damage by a surface that went away.
    pub destroyed: u64,
    /// Damage by a change of the windows without a commit (moved, raised, hidden, shown).
    pub scene: u64,
    /// Damage by something drawn that moved without a commit or a change of the windows.
    pub moved: u64,
    /// Damage by the pointer's cursor moving.
    pub cursor: u64,
    /// Damage by what the outputs show on their scanouts alone (the capture indicator).
    pub scanout: u64,
    /// Damage by the backend's device rebuilt.
    pub rebuilt: u64,
    /// Damage by the backend's moving debug scene.
    pub debug_scene: u64,
    /// The iterations that asked for an animation's next frame.
    pub animating: u64,
    /// The iterations that asked the output to answer frame callbacks.
    pub callbacks: u64,
}

/// An output's present attempts by what they ended in. A count an answer leaves out reads
/// as 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attempts {
    /// A frame was queued for display.
    pub submitted: u64,
    /// Nothing was damaged: nothing was drawn.
    pub skipped: u64,
    /// Nothing was damaged; the captures that waited were drawn without a frame.
    pub captured: u64,
    /// The present failed.
    pub failed: u64,
}

/// One frame queued for display, or a submission of captures without a frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameTime {
    /// The frame's id on its output: each frame queued for display is one more than the one
    /// before (m5a-plan 4.10). Absent for captures submitted without a frame, and from a
    /// kokeWM without frame ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<u64>,
    /// The GPU point of its work (its submission's number on the device's timeline). Absent
    /// for a frame the GPU did no work for (its planes changed, or it shows an earlier
    /// frame's contents again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<u64>,
    /// When it began rendering, in CLOCK_MONOTONIC nanoseconds.
    pub t_render_ns: u64,
    /// The GPU time of its passes.
    pub gpu: GpuTime,
    /// How its start was planned (m5a-plan 4.7). Absent for a frame whose start was not
    /// planned (captures without a frame, a backend that plans none, a kokeWM before M5a).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<FrameStart>,
    /// TTY presentation timing, absent for captures, other backends and older compositors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<FrameTiming>,
}

/// One queued frame. Times are CLOCK_MONOTONIC nanoseconds, intervals are nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameTiming {
    /// Whether the DRM event supplied a usable timestamp.
    pub state: FlipState,
    /// Earliest applied client commit taken for this output's scene, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t_client_commit_ns: Option<u64>,
    /// When the compositor's successful present call returned.
    pub t_submit_ns: u64,
    /// Applied client commit to present return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_to_submit_ns: Option<u64>,
    /// Present call duration, including rendering and queueing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_to_submit_ns: Option<u64>,
    /// Monotonic DRM flip timestamp, which may estimate the end of vblank.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t_flip_ns: Option<u64>,
    /// Present return to DRM flip. Absent when the flip stamp precedes present return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submit_to_flip_ns: Option<u64>,
    /// Time since the preceding valid flip on the same output and pacing mode, including idle time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_ns: Option<u64>,
    /// Flip minus the estimated presentation target, only with fixed pacing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_deviation_ns: Option<i64>,
    /// Whether VRR was active at the flip, absent until a flip is taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vrr: Option<bool>,
}

/// Quality and availability of a queued frame's presentation sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlipState {
    /// Waiting for the flip.
    Pending,
    /// A valid monotonic DRM timestamp was received.
    Measured,
    /// No comparable monotonic DRM timestamp.
    NoTimestamp,
    /// Inconsistent or out-of-order timestamps.
    InvalidOrder,
    /// The flip could not be taken.
    Failed,
    /// The output's timing was reset before the flip.
    Reset,
    /// A state sent by a newer compositor that this client does not recognize.
    #[serde(other)]
    Unknown,
}

/// How a frame's start was planned (m5a-plan 4.7): for its target, from an estimate of its
/// cost, at once or later than the decision to draw it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameStart {
    /// The target presentation time it was drawn for, in CLOCK_MONOTONIC nanoseconds.
    pub target_ns: u64,
    /// The class of its cost: `composite`, `cursor-only` or `scanout`.
    pub class: String,
    /// The estimate of its cost the plan used, if there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_ns: Option<u64>,
    /// `planned`, or why it started at once (`cold`, `untrusted`, `after-miss`,
    /// `new-path-kind`, `no-headroom`, `not-later`, `sparse`, `vrr`, `disabled`).
    pub reason: String,
    /// How much later than the decision a planned start was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_ns: Option<u64>,
    /// Its estimate was beyond the simulation's longest step: it started at once for the
    /// last vblank within it.
    #[serde(default)]
    pub overload: bool,
    /// How its wait ended, if not on time: `late` (its timer fired late, by `late_ns`), or
    /// `early:<why>` (drawn ahead of its start: `effect-started`, `capture-started`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replan: Option<String>,
    /// How late its timer fired, with `replan` `late`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_ns: Option<u64>,
}

/// The payload of
/// [`Request::DebugSchedulerPredictive`](crate::Request::DebugSchedulerPredictive): whether
/// the renders' starts are predicted now.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scheduler {
    /// The predictive start is on.
    pub predictive: bool,
}

/// What is known of a frame's GPU time, by its `state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum GpuTime {
    /// The GPU did no work for the frame.
    NoWork,
    /// The frame's GPU work has not completed yet.
    Pending,
    /// Not known: the GPU writes no timestamps, or they could not be read.
    Unknown,
    /// The time of each pass in nanoseconds: the uploads, the scene passes, the backdrop
    /// passes, the encode and the captures' encodes and readbacks.
    Measured {
        /// The uploads.
        upload_ns: u64,
        /// The scene passes.
        scene_ns: u64,
        /// The backdrop passes.
        backdrop_ns: u64,
        /// The encode.
        encode_ns: u64,
        /// The captures' encodes and readbacks (m3-plan C4). Absent (an older kokeWM): 0.
        #[serde(default)]
        capture_ns: u64,
        /// The snapshot passes, if the submission recorded any (M4). Absent: none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_ns: Option<u64>,
        /// The layer passes, if the submission recorded any (M4). Absent: none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer_ns: Option<u64>,
        /// The mip generation, if the submission recorded any (M4). Absent: none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mip_gen_ns: Option<u64>,
        /// The post-processing, if the frame had any (M4). Absent: none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        post_ns: Option<u64>,
        /// The blur passes of the decorations' glasses, if the frame blurred any (M8;
        /// judgment-log 133): a frame whose glasses drew only the blurs they kept has none,
        /// which is not a blur of no cost. Absent: none, or an older kokeWM.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        blur_ns: Option<u64>,
    },
}

/// The payload of [`Request::EffectsStatus`](crate::Request::EffectsStatus) and
/// [`Request::EffectsReset`](crate::Request::EffectsReset): the heavy effects (m4-plan G7,
/// G8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effects {
    /// How the trial markers are kept: `on`, `bypassed` (`--debug-no-trial-markers`) or
    /// `off` (then no heavy effect runs).
    pub markers: String,
    /// Why the markers are off; empty otherwise.
    #[serde(default)]
    pub markers_off: String,
    /// The build the markers are kept for; empty unless they are on.
    #[serde(default)]
    pub build: String,
    /// Every heavy effect.
    pub effects: Vec<EffectState>,
    /// The GPU time budget's windows that hold measurements now.
    #[serde(default)]
    pub windows: Vec<BudgetWindow>,
    /// Each output's backdrop blur (M6; none from an older kokeWM, and none for an output
    /// that never drew a glass).
    #[serde(default)]
    pub blur: Vec<OutputBlur>,
    /// The policy's declarations the CPU watch stopped for the session (M7, m7-plan 4.11;
    /// none from an older kokeWM, and left out of the JSON when there is none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stopped: Vec<StoppedDeclaration>,
    /// Where the effects come from now (M7, m7-plan 4.8): `declared` (the policy's set),
    /// `default` (kokeWM's copy of the policy's default tier) or `emergency` (neither: the
    /// transitions are at once). Empty from an older kokeWM (left out of the JSON).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// kokeWM's copy of the policy's declarations (M7, m7-plan 4.8); none from an older
    /// kokeWM or a session that keeps none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<DeclaredCopy>,
    /// Where the simulations a moved window runs come from now (M7, m7-plan 4.5, 4.8):
    /// `declared` (the policy's set), `default` (kokeWM's copy of the policy's default tier)
    /// or `none` (no wobble). Empty from an older kokeWM (left out of the JSON).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub simulation_source: String,
    /// The declared simulations kokeWM holds from that source, by id (M7; none from an older
    /// kokeWM, and left out of the JSON when there is none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub simulations: Vec<SimulationState>,
    /// How many declared windows the simulations' catch-up cap jumped to rest in the session
    /// (M7, m7-plan 4.11: a frame's catch-up over the simulations' share). 0 from an older
    /// kokeWM (left out of the JSON when 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub forced_rests: u64,
    /// Where the declared overview modes come from now (M7, m7-plan 4.6, 4.8): `declared`
    /// (the policy's set), `default` (kokeWM's copy of the policy's default tier), `emergency`
    /// (neither: no overview mode opens, M7's O4 on) or `none` (neither, from a kokeWM before
    /// O4: its built-in modes open). Empty from an older kokeWM (left out of the JSON).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub overview_source: String,
    /// The declared overview modes' sends of a window into another workspace in the session
    /// (M8, m8-plan 3.3): those that changed a window's group or place, one per send (its
    /// family moved with it; a drop within its own workspace too). 0 from an older kokeWM (left
    /// out of the JSON when 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub overview_sends: u64,
    /// The sends the check just before did not send: the window went or left the mode's
    /// output, or the group left the output's grid (M8). 0 from an older kokeWM (left out of
    /// the JSON when 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub overview_sends_not_sent: u64,
    /// The declared overview modes kokeWM holds from that source and the ids whose last
    /// declaration it refused, by id (M7; none from an older kokeWM, and left out of the JSON
    /// when there is none). No declared mode opens before M7's O3.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overviews: Vec<OverviewModeState>,
    /// The users' shaders kokeWM knows of (M7, m7-plan 4.7; G5, J-5566): those the policy
    /// declared, and those its trial records quarantined with this build, by their keys. None
    /// from an older kokeWM or a session without user shaders (left out of the JSON then).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shaders: Vec<ShaderState>,
}

/// A user's shader kokeWM knows of (m7-plan 4.7's シェーダの状態 and 試用中の印).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaderState {
    /// Its key: the SHA-256 of the words the policy declared, as 64 lowercase hex digits.
    pub key: String,
    /// What kokeWM makes of it: `absent` (no declaration of it is held now), `checking` (its
    /// check runs), `ready` (checked; it draws once its pipeline is built), `rejected` (the
    /// check or the pipeline's build refused it: see `reason`) or `quarantined` (its trial
    /// failed with this build; a declaration of it is refused until `effects reset`).
    pub state: String,
    /// Why it was rejected, while `rejected`: a `ShaderRejection` name of the contract, such
    /// as `LOOP` or `COMPILE_BUDGET`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What its trial markers say with this build: `untried`, `trying`, `proven` or
    /// `quarantined`.
    pub trial: String,
    /// `user` when the GPU time watch of the user draws sent it back to its fallback for the
    /// session (a reload or `effects reset` brings it back); none otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverted: Option<String>,
    /// While `ready`, where its pipeline is: `pending` (its effects draw their fallback until it
    /// is built) or `built`. None otherwise, and from an older kokeWM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<String>,
}

/// A declared overview mode kokeWM holds, or an id whose last declaration it refused (m7-plan
/// 4.6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverviewModeState {
    /// The policy's ID of it.
    pub id: u32,
    /// kokeWM's revision of the ID; none when kokeWM holds no body of it (its declarations were
    /// refused).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    /// Of the default package's mark.
    #[serde(default)]
    pub default_package: bool,
    /// Where its items come from: `group_grid`, `group_row`, `output_windows` or
    /// `shown_output_windows` (empty when kokeWM holds no body of it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// The draw paths its scene uses, each with its heavy effect's trial and budget: `expo`,
    /// `cube` or `switcher` (none: the windows in place alone).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub draw_paths: Vec<String>,
    /// Why kokeWM refused the last declaration of the ID (it keeps the one before, if any).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// Why it does not open for the session: `cpu` (the CPU watch). A configuration reload,
    /// `effects reset` or a new revision brings it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// Where it is open now, if it is (M7's O3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<OverviewModeOpen>,
}

/// Where a declared overview mode is open (M7's O3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverviewModeOpen {
    /// Its output's name.
    pub output: String,
    /// `opening`, `active` or `closing`.
    pub phase: String,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A declared simulation kokeWM holds (m7-plan 4.5): its id, kokeWM's revision of it, and
/// whether it is stopped for the session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationState {
    /// The policy's ID of it.
    pub id: u32,
    /// kokeWM's revision of the ID.
    pub revision: u64,
    /// Of the default package's mark.
    pub default_package: bool,
    /// Why it is stopped for the session: `cpu` (the CPU watch) or `not finite` (a value of
    /// its state went NaN or infinite); none while it runs. A configuration reload,
    /// `effects reset` or a new revision brings it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// The config.toml value that turns every rule of it off (`effects.wobbly.enabled` read
    /// false, say): no window takes it until the value turns on. None while a rule of it
    /// holds, and from a kokeWM before M7's CP-M7-3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_by_config: Option<String>,
}

/// kokeWM's copy of the policy's declarations (m7-plan 4.8): what it wrote and read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaredCopy {
    /// No writable state directory: no copy is kept.
    pub disabled: bool,
    /// The file's bytes.
    pub bytes: u64,
    /// The writes done this session.
    pub writes: u64,
    /// The copies (or tiers of one) read and not used.
    pub unusable: u64,
    /// The tiers past the copy's cap, kept as they were.
    pub too_large: u64,
    /// The writes that failed.
    pub failed: u64,
}

/// A declaration of the policy the CPU watch stopped (m7-plan 4.11): it took more than its
/// kind's share of the main loop. A configuration reload, `effects reset` or a new revision of
/// its ID brings it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoppedDeclaration {
    /// `effect`, `simulation` or `overview`.
    pub kind: String,
    /// The policy's ID of it.
    pub id: u32,
    /// kokeWM's revision of the ID.
    pub revision: u64,
    /// Why: `cpu`.
    pub reason: String,
    /// The median of its frames in the watch's window, in nanoseconds.
    pub median_ns: u64,
    /// The longest of them.
    pub longest_ns: u64,
    /// The built-in effect a default package's effect stands for, such as `slide`; none for
    /// the policy's own effects (and from an older kokeWM).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stands_for: Option<String>,
}

/// One output's backdrop blur (m6-plan 4.3a "ぼかしの落とし", 4.11's blur row): what its
/// watch lets its glasses do now, and how often they blurred.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputBlur {
    /// The output's connector name.
    pub output: String,
    /// `enabled` (its glasses blur), `fallback` (they draw their tint alone for a cooling) or
    /// `probe` (they blur again and are measured).
    pub state: String,
    /// Why it fell back, while it is `fallback`: `overrun` (its frames' blur overran the
    /// budget), `probe` (a probe's did) or `allocation` (the blur's images could not be
    /// made).
    #[serde(default)]
    pub reason: Option<String>,
    /// How long the fallback's cooling still runs, in milliseconds, while it is `fallback`
    /// (0: the next frame probes).
    #[serde(default)]
    pub cooling_left_ms: Option<u64>,
    /// The cooling of its next fallback, in milliseconds.
    pub next_cooling_ms: u64,
    /// The blurs computed since the GPU device was made.
    pub blurs: u64,
    /// The frames that drew a glass's previous blur instead.
    pub reuses: u64,
    /// The batches the computed blurs were run in.
    pub batches: u64,
    /// The glasses of its latest frame past its blur area (twice its pixels, taken from the
    /// frontmost window down) that drew their tint alone: the blur the output kept of them
    /// had been stale (something below changed since) for longer than a quarter second
    /// (judgment-log 131, 134). 0 from an older kokeWM (left out of the JSON when 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub past_area: u64,
    /// Those of all its frames in the session, each glass once a frame (as `reuses` counts).
    /// 0 from an older kokeWM (left out of the JSON when 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub past_area_total: u64,
    /// The glasses of its latest frame past its blur area that drew the blur the output kept
    /// of them in place of a new one, each blurred again in turn once something below it
    /// changed (none of `past_area`; judgment-log 134). 0 from an older kokeWM (left out of
    /// the JSON when 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub past_area_kept: u64,
    /// The glasses of its latest frame that it let blur where an effect draws their windows
    /// scaled and moved, at their alpha (an opening window's zoom, a minimize's flight, a
    /// fade, a crossfade, a window kept translucent; judgment-log 136): each blurs anew in a
    /// frame its map or alpha or what lies under it changed, and draws the blur it made while
    /// still, so a window kept translucent counts in every frame. 0 from an older kokeWM (left
    /// out of the JSON when 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mapped: u64,
    /// Those of all its frames in the session, each glass once a frame. 0 from an older
    /// kokeWM (left out of the JSON when 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mapped_total: u64,
}

/// One heavy effect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectState {
    /// Its name, such as `zap`.
    pub name: String,
    /// What its trial markers say with this build: `untried`, `trying`, `proven` or
    /// `quarantined`.
    pub trial: String,
    /// The kind of pass whose budget sent it back to its default this session, if one did.
    #[serde(default)]
    pub reverted: Option<String>,
}

/// One window of the GPU time budget's monitor (the latest 2 s of a kind of pass), or of the
/// CPU watch (the latest 2 s of a declaration's frames: m7-plan 4.11).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetWindow {
    /// The kind of pass: `snapshot`, `layer`, `mip-gen`, `post` or `user` (the draws of users'
    /// shaders, M7); `cpu` for the CPU watch's (a declaration's main-thread CPU time a frame,
    /// its budget the kind's share).
    pub pass: String,
    /// The output's connector name for a per-output kind (`post`, `user`); empty for the
    /// device's.
    #[serde(default)]
    pub output: String,
    /// The declaration a `cpu` window watches, as `effect 3 r2` (kind, ID, revision); empty
    /// for the others (left out of the JSON).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub declaration: String,
    /// The kind's budget per submission, in nanoseconds (an overrun is twice that).
    pub budget_ns: u64,
    /// The measured submissions in the window.
    pub submissions: u64,
    /// Those of them that overran the budget.
    pub over: u64,
}

/// The payload of [`Request::DebugUi`](crate::Request::DebugUi): the decorations kokeWM
/// holds (m6-plan 3 の 49). Titles are never given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ui {
    /// The counts of the decorations of every window, by name, in kokeWM's order (such as
    /// `nodes`, the nodes their live revisions hold, or `refused`, the holdings the budget
    /// refused).
    pub counts: Vec<UiCount>,
    /// The mapped toplevels in the order they mapped, or the one asked for alone.
    pub windows: Vec<UiWindow>,
}

/// One count of [`Ui`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiCount {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: u64,
}

/// One mapped toplevel's decoration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiWindow {
    /// Its identifier, as in [`Toplevel`].
    pub id: String,
    /// Its app_id (empty if its client set none).
    pub app_id: String,
    /// What it shows: `decorated` (a decoration's revision), `emergency` (kokeWM's emergency
    /// frame), `bare` (no decoration: its client decorates it, or it is fullscreen) or
    /// `unknown` (kokeWM holds no decoration of it).
    pub shows: String,
    /// The revision it shows, when `decorated`: every change of its decoration is a new
    /// one, of a higher number.
    #[serde(default)]
    pub revision: Option<u64>,
    /// The insets around its client area, in logical px.
    pub insets: UiInsets,
    /// The nodes of the tree it shows (0 unless `decorated`).
    #[serde(default)]
    pub nodes: u64,
    /// The text form of its decoration (koke-ui's golden form: layout, nodes, hits, scene;
    /// a title by its length only), when this window alone was asked for and is
    /// `decorated`.
    #[serde(default)]
    pub text: Option<String>,
    /// Where the next page of the text form starts, when `text` is a page that does not end
    /// it (a text form comes in pages of at most 128 KiB: ask again with
    /// [`TextPage`](crate::TextPage) `{revision, from: text_next}`); absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_next: Option<u64>,
}

/// Insets around a client area, in logical px.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiInsets {
    /// Above.
    pub top: u32,
    /// Right.
    pub right: u32,
    /// Below.
    pub bottom: u32,
    /// Left.
    pub left: u32,
}

/// The payload of [`Request::DebugCapture`](crate::Request::DebugCapture): the capture
/// sessions now, in the order they started (m3-plan C4). Titles are never given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captures {
    /// The sessions.
    pub sessions: Vec<CaptureSession>,
    /// The bytes of what the captures hold: their own images, offscreens and readbacks.
    pub buffer_bytes: u64,
}

/// One capture session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureSession {
    /// Its number, never used again while kokeWM runs.
    pub id: u64,
    /// What it captures: `output` or `toplevel`.
    pub source: String,
    /// The output's connector name, or the toplevel's identifier (as `debug toplevels`).
    pub target: String,
    /// Where its frames go: `image-copy` (ext-image-copy-capture) or `image-copy-cursor`
    /// (its cursor session).
    pub sink: String,
    /// Its client's process id, if known.
    pub pid: Option<u32>,
    /// Its client's executable (empty if unknown).
    pub exe: String,
    /// How its frames show the cursor: `hidden`, `embedded` or `metadata`.
    pub cursor: String,
    /// The width of its buffers in pixels.
    pub width: u32,
    /// The height of its buffers in pixels.
    pub height: u32,
    /// How its last frame reached its buffer: `shm`, `dmabuf`, or empty before one.
    pub path: String,
    /// The time between its frames in nanoseconds; `null` for a session whose client asks
    /// for each frame.
    pub interval_ns: Option<u64>,
    /// The frames it delivered.
    pub frames: u64,
    /// The frames that were due but found no buffer free.
    pub missed: u64,
    /// The frames that came an interval or more late.
    pub late: u64,
    /// The frames of a source that shows HDR (an HDR output, a window's layer) clipped to
    /// SDR white while it showed content that may go beyond it (no HDR window).
    pub hdr_clipped: u64,
    /// The frames of a source that shows HDR tone mapped toward SDR white (while an HDR
    /// window showed, and a second after). Absent from an older kokeWM's answer: 0.
    #[serde(default)]
    pub hdr_tonemapped_frames: u64,
}

/// The payload of [`Request::DebugSurfaces`](crate::Request::DebugSurfaces): the surfaces of
/// the mapped toplevels in the order they mapped, each toplevel's own surface before its
/// subsurfaces (in the order of its surface tree), with the color kokeWM applies to each as
/// its latest commit left it (m5b-plan 4.2). Titles are never given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Surfaces {
    /// The surfaces.
    pub surfaces: Vec<SurfaceColor>,
}

/// One surface's color.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceColor {
    /// Its toplevel's identifier (as `debug toplevels`).
    pub toplevel: String,
    /// Its toplevel's app_id (empty if its client set none).
    pub app_id: String,
    /// `toplevel` for the toplevel's own surface, `subsurface` for one of its subsurfaces.
    pub role: String,
    /// The fourcc of the buffer it shows, such as `NV12` or `XR30`; `null` without one.
    pub format: Option<String>,
    /// The buffer's DRM modifier for a dmabuf; `null` for shm or without a buffer.
    pub modifier: Option<u64>,
    /// The modifier's libdrm name if kokeWM knows it, such as `I915_4_TILED`.
    pub modifier_name: Option<String>,
    /// The image description its content is in (color-management-v1); `null`: untagged.
    pub description: Option<SurfaceDescription>,
    /// Its color-representation-v1 metadata.
    pub representation: SurfaceRepresentation,
    /// Whether its buffer's values are decoded into the blend space (false: drawn as they
    /// are, untagged).
    pub decoded: bool,
    /// Color eligibility for an 8-bit SDR target, independent of actual plane assignment: `eligible`,
    /// `composited:<why>` (`format`, `alpha`, `representation`, `color-managed`,
    /// `output-encode`), or `no-buffer`.
    pub scanout: String,
}

/// A surface's image description. Luminances are in cd/m², chromaticities CIE 1931 xy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceDescription {
    /// The transfer function, as the protocol names it: `gamma22`, `st2084_pq`, ...
    pub tf: String,
    /// The primaries, by the protocol's name if they have one (`srgb`, `bt2020`).
    pub primaries_named: Option<String>,
    /// The primaries' red, green, blue and white.
    pub primaries: Chromaticities,
    /// The luminance of the signal: its minimum, its maximum and its reference white.
    pub luminance: SignalLuminance,
    /// The mastering display's primaries, if stated.
    pub mastering_primaries: Option<Chromaticities>,
    /// The mastering display's minimum and maximum luminance, if stated.
    pub mastering_luminance: Option<TargetLuminance>,
    /// The brightest light of the content, if stated.
    pub max_cll: Option<f64>,
    /// The brightest frame average, if stated.
    pub max_fall: Option<f64>,
}

/// A surface's color-representation metadata, each value `null` while the client has not
/// set it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceRepresentation {
    /// `premultiplied_electrical` (also when unset), `premultiplied_optical` or `straight`.
    pub alpha: String,
    /// The matrix coefficients: `identity`, `bt601`, `bt709` or `bt2020`.
    pub coefficients: Option<String>,
    /// The range: `full` or `limited`.
    pub range: Option<String>,
    /// The chroma location: `type_0` to `type_5`.
    pub chroma_location: Option<String>,
}

/// The payload of [`Request::ScreenshotWindow`](crate::Request::ScreenshotWindow): the name
/// of the shot until its outcome is told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenshotTicket {
    /// `shot-` and 16 hexadecimal digits, never a window's identifier.
    pub ticket: String,
}

/// The payload of [`Request::ScreenshotStatus`](crate::Request::ScreenshotStatus): where a
/// window's shot is, by its `state`. A shot that failed is the request's `failed` error.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ScreenshotStatus {
    /// Not written yet: ask again.
    Pending,
    /// Written into kokeWM's spool.
    Written {
        /// The absolute path of the picture (`<ticket>.png` in kokeWM's spool directory), a
        /// PNG with alpha. The asker takes it and removes it; kokeWM removes it 30 s after it
        /// was written otherwise.
        path: String,
        /// The picture's width in pixels.
        width: u32,
        /// The picture's height in pixels.
        height: u32,
        /// The scale the window was drawn at: its own output's.
        scale: f64,
        /// kokeWM's frame (and the shadow, if asked) is drawn around the window.
        dressed: bool,
        /// Why the window was drawn without kokeWM's frame, when it was (its own surfaces
        /// only); absent when dressed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undressed: Option<String>,
        /// Every text and image the frame looked up was up; false: the shot waited its bound
        /// and was drawn with what was up (undressed too, when its frame drew nothing yet).
        /// Pieces past the shot's budget of draw operations are left out either way, as on
        /// screen.
        ready: bool,
    },
}

/// The payload `value` as `T`.
pub fn decode<T: DeserializeOwned>(value: Value) -> Result<T, IpcError> {
    serde_json::from_value(value).map_err(IpcError::Malformed)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Census, CensusKind, Mirror, Mode, Output, Outputs, Version, decode};
    use crate::IpcError;

    fn dp2() -> Output {
        Output {
            name: "DP-2".into(),
            make: "Maker".into(),
            model: "27M2V".into(),
            serial: String::new(),
            mode: Mode {
                width: 3840,
                height: 2160,
                refresh_mhz: Some(143_998),
            },
            scale: 1.5,
            transform: "normal".into(),
            x: 1920,
            y: 0,
            width: 2560,
            height: 1440,
            hdr: true,
            sdr_white: Some(203.0),
            is_virtual: false,
        }
    }

    fn hdmi1(source: Option<&str>) -> Mirror {
        Mirror {
            name: "HDMI-A-1".into(),
            make: "Maker".into(),
            model: "Projector".into(),
            serial: String::new(),
            mode: Mode {
                width: 1920,
                height: 1080,
                refresh_mhz: Some(60_000),
            },
            transform: "180".into(),
            hdr: false,
            source: source.map(Into::into),
        }
    }

    #[test]
    fn frames_have_their_documented_json() {
        let frames = super::Frames {
            outputs: vec![super::OutputFrames {
                name: "DP-2".into(),
                counts: None,
                frames: vec![
                    super::FrameTime {
                        frame: Some(7),
                        point: Some(41),
                        t_render_ns: 1000,
                        timing: None,
                        start: None,
                        gpu: super::GpuTime::Measured {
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
                        },
                    },
                    super::FrameTime {
                        frame: Some(8),
                        point: Some(42),
                        t_render_ns: 2000,
                        timing: None,
                        start: None,
                        gpu: super::GpuTime::Unknown,
                    },
                    super::FrameTime {
                        frame: Some(9),
                        point: None,
                        t_render_ns: 3000,
                        timing: None,
                        start: None,
                        gpu: super::GpuTime::NoWork,
                    },
                    super::FrameTime {
                        frame: None,
                        point: Some(43),
                        t_render_ns: 4000,
                        timing: None,
                        start: None,
                        gpu: super::GpuTime::Pending,
                    },
                ],
            }],
            reverted: vec![super::RevertedEffect {
                name: "expo".into(),
                pass: "layer".into(),
            }],
        };
        let value = json!({"outputs": [{"name": "DP-2", "frames": [
            {"frame": 7, "point": 41, "t_render_ns": 1000, "gpu": {"state": "measured",
             "upload_ns": 1, "scene_ns": 2, "backdrop_ns": 3, "encode_ns": 4, "capture_ns": 5,
             "layer_ns": 6}},
            {"frame": 8, "point": 42, "t_render_ns": 2000, "gpu": {"state": "unknown"}},
            {"frame": 9, "t_render_ns": 3000, "gpu": {"state": "no_work"}},
            {"point": 43, "t_render_ns": 4000, "gpu": {"state": "pending"}},
        ]}], "reverted": [{"name": "expo", "pass": "layer"}]});
        assert_eq!(serde_json::to_value(&frames).unwrap(), value);
        assert_eq!(decode::<super::Frames>(value).unwrap(), frames);
        assert_eq!(
            serde_json::to_value(super::GpuTime::Pending).unwrap(),
            json!({"state": "pending"})
        );
    }

    /// Judgment-log 146.3: an output's counts have their documented JSON, every field written
    /// (zeros too: the shape is fixed), and read back as written.
    #[test]
    fn an_outputs_counts_have_their_documented_json() {
        let frames = super::OutputFrames {
            name: "DP-2".into(),
            frames: vec![],
            counts: Some(super::OutputCounts {
                output_id: 3,
                iterations: 5021,
                asks: super::Asks {
                    damaged: 812,
                    commit: 640,
                    destroyed: 1,
                    scene: 12,
                    moved: 2,
                    cursor: 150,
                    scanout: 0,
                    rebuilt: 0,
                    debug_scene: 0,
                    animating: 7,
                    callbacks: 30,
                },
                attempts: super::Attempts {
                    submitted: 70,
                    skipped: 826,
                    captured: 0,
                    failed: 4,
                },
                wl_outputs: 17,
            }),
        };
        let value = json!({"name": "DP-2", "frames": [], "counts": {"output_id": 3,
            "iterations": 5021, "asks": {"damaged": 812, "commit": 640, "destroyed": 1,
            "scene": 12, "moved": 2, "cursor": 150, "scanout": 0, "rebuilt": 0,
            "debug_scene": 0, "animating": 7, "callbacks": 30}, "attempts": {"submitted": 70,
            "skipped": 826, "captured": 0, "failed": 4}, "wl_outputs": 17}});
        assert_eq!(serde_json::to_value(&frames).unwrap(), value);
        assert_eq!(decode::<super::OutputFrames>(value).unwrap(), frames);
    }

    /// Judgment-log 146.3, both directions of the compatibility: a kokeWM that does not count
    /// leaves `counts` out, and its answer reads as none; this version reads an answer with
    /// fields it does not know (a later kokeWM's), and the reader of a kokectl before the
    /// counts (its `OutputFrames` had the name and the frames alone) reads an answer with them.
    #[test]
    fn counts_are_left_out_without_them_and_readers_skip_what_they_do_not_know() {
        let without = super::OutputFrames {
            name: "DP-2".into(),
            frames: vec![],
            counts: None,
        };
        assert_eq!(
            serde_json::to_value(&without).unwrap(),
            json!({"name": "DP-2", "frames": []})
        );
        let older = json!({"outputs": [{"name": "DP-2", "frames": []}]});
        assert_eq!(
            decode::<super::Frames>(older).unwrap().outputs[0].counts,
            None
        );

        let counts = json!({"output_id": 1, "iterations": 2, "asks": {"damaged": 1,
            "commit": 1, "destroyed": 0, "scene": 0, "moved": 0, "cursor": 0, "scanout": 0,
            "rebuilt": 0, "debug_scene": 0, "animating": 0, "callbacks": 0, "later": 9},
            "attempts": {"submitted": 1, "skipped": 0, "captured": 0, "failed": 0, "later": 9},
            "wl_outputs": 1, "later": 9});
        let later = json!({"outputs": [{"name": "DP-2", "frames": [], "counts": counts,
            "later": 9}], "later": 9});
        let read = decode::<super::Frames>(later.clone()).unwrap();
        let read = read.outputs[0].counts.expect("the counts");
        assert_eq!((read.output_id, read.attempts.submitted), (1, 1));

        /// `OutputFrames` before the counts.
        #[derive(Debug, PartialEq, serde::Deserialize)]
        struct Before {
            name: String,
            frames: Vec<super::FrameTime>,
        }
        /// `Frames` of that version.
        #[derive(Debug, serde::Deserialize)]
        struct FramesBefore {
            outputs: Vec<Before>,
        }
        let read: FramesBefore = decode(later).unwrap();
        assert_eq!(
            read.outputs,
            [Before {
                name: "DP-2".into(),
                frames: vec![]
            }]
        );
    }

    /// Judgment-log 146.4 (M7): an ask or an outcome that an answer leaves out (a later kokeWM
    /// that dropped one) reads as 0, and the rest as written.
    #[test]
    fn counts_read_an_ask_or_an_outcome_left_out_as_zero() {
        let counts = json!({"output_id": 1, "iterations": 2, "asks": {"damaged": 1,
            "commit": 1}, "attempts": {"submitted": 1}, "wl_outputs": 1});
        let read = decode::<super::OutputCounts>(counts).unwrap();
        assert_eq!(
            read.asks,
            super::Asks {
                damaged: 1,
                commit: 1,
                ..super::Asks::default()
            }
        );
        assert_eq!(
            read.attempts,
            super::Attempts {
                submitted: 1,
                ..super::Attempts::default()
            }
        );
        assert_eq!(
            (read.output_id, read.iterations, read.wl_outputs),
            (1, 2, 1)
        );
    }

    /// m5a-plan T2 (4.7's visibility): a frame tells how its start was planned: its target,
    /// the class and estimate of its cost, `planned` with how much later it started or why it
    /// started at once, an overload, and how the waiting plan ended (`late` with how late its
    /// timer fired, or `early` for why it was drawn ahead of it). A frame of a kokeWM that told
    /// none has none.
    #[test]
    fn a_frame_time_tells_its_start() {
        let frame = super::FrameTime {
            frame: Some(7),
            point: Some(41),
            t_render_ns: 1000,
            timing: None,
            gpu: super::GpuTime::Unknown,
            start: Some(super::FrameStart {
                target_ns: 7000,
                class: "composite".into(),
                estimate_ns: Some(3000),
                reason: "planned".into(),
                offset_ns: Some(500),
                overload: false,
                replan: Some("late".into()),
                late_ns: Some(800),
            }),
        };
        let value = json!({"frame": 7, "point": 41, "t_render_ns": 1000,
            "gpu": {"state": "unknown"}, "start": {"target_ns": 7000, "class": "composite",
            "estimate_ns": 3000, "reason": "planned", "offset_ns": 500, "overload": false,
            "replan": "late", "late_ns": 800}});
        assert_eq!(serde_json::to_value(&frame).unwrap(), value);
        assert_eq!(decode::<super::FrameTime>(value).unwrap(), frame);
        let older = json!({"point": 41, "t_render_ns": 1000, "gpu": {"state": "unknown"}});
        assert_eq!(decode::<super::FrameTime>(older).unwrap().start, None);
        let scheduler = super::Scheduler { predictive: true };
        assert_eq!(
            serde_json::to_value(scheduler).unwrap(),
            json!({"predictive": true})
        );
    }

    /// The time of the captures' encodes and readbacks (m3-plan C4) reads as 0 from a
    /// kokeWM that did not tell it.
    #[test]
    fn a_frame_time_without_its_capture_pass_has_none() {
        let value = json!({"state": "measured", "upload_ns": 1, "scene_ns": 2,
                           "backdrop_ns": 3, "encode_ns": 4});
        assert_eq!(
            decode::<super::GpuTime>(value).unwrap(),
            super::GpuTime::Measured {
                upload_ns: 1,
                scene_ns: 2,
                backdrop_ns: 3,
                encode_ns: 4,
                capture_ns: 0,
                snapshot_ns: None,
                layer_ns: None,
                mip_gen_ns: None,
                post_ns: None,
                blur_ns: None,
            }
        );
        let older = json!({"outputs": []});
        assert_eq!(decode::<super::Frames>(older).unwrap().reverted, []);
    }

    /// Judgment-log 133: a measured frame tells the GPU time of its glasses' blur passes
    /// (`blur_ns`) when it blurred any. A frame that blurred none (its glasses drew the blurs
    /// they kept, or it has none) leaves the field out, and a kokeWM that does not tell it
    /// reads as none.
    #[test]
    fn a_frame_time_tells_its_blur_passes() {
        let measured = |blur_ns| super::GpuTime::Measured {
            upload_ns: 1,
            scene_ns: 2,
            backdrop_ns: 3,
            encode_ns: 4,
            capture_ns: 5,
            snapshot_ns: None,
            layer_ns: None,
            mip_gen_ns: None,
            post_ns: None,
            blur_ns,
        };
        let blurred = json!({"state": "measured", "upload_ns": 1, "scene_ns": 2,
            "backdrop_ns": 3, "encode_ns": 4, "capture_ns": 5, "blur_ns": 700});
        assert_eq!(serde_json::to_value(measured(Some(700))).unwrap(), blurred);
        assert_eq!(
            decode::<super::GpuTime>(blurred).unwrap(),
            measured(Some(700))
        );
        let without = json!({"state": "measured", "upload_ns": 1, "scene_ns": 2,
            "backdrop_ns": 3, "encode_ns": 4, "capture_ns": 5});
        assert_eq!(serde_json::to_value(measured(None)).unwrap(), without);
        assert_eq!(decode::<super::GpuTime>(without).unwrap(), measured(None));
    }

    /// A frame time from a kokeWM without frame ids (before M5a) has none, and its point.
    #[test]
    fn a_frame_time_without_its_frame_id_has_none() {
        let older = json!({"point": 41, "t_render_ns": 1000, "gpu": {"state": "unknown"}});
        assert_eq!(
            decode::<super::FrameTime>(older).unwrap(),
            super::FrameTime {
                frame: None,
                point: Some(41),
                t_render_ns: 1000,
                timing: None,
                start: None,
                gpu: super::GpuTime::Unknown,
            }
        );
    }

    /// m4-plan G7, G8: the heavy effects, their markers and the budget's windows.
    #[test]
    fn effects_have_their_documented_json() {
        let effects = super::Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: "exe-1-2-3-4.000000005".into(),
            effects: vec![
                super::EffectState {
                    name: "zap".into(),
                    trial: "proven".into(),
                    reverted: None,
                },
                super::EffectState {
                    name: "expo".into(),
                    trial: "trying".into(),
                    reverted: Some("layer".into()),
                },
            ],
            windows: vec![super::BudgetWindow {
                pass: "post".into(),
                output: "DP-2".into(),
                declaration: String::new(),
                budget_ns: 1_000_000,
                submissions: 30,
                over: 2,
            }],
            blur: vec![],
            stopped: vec![],
            source: String::new(),
            copy: None,
            simulation_source: String::new(),
            simulations: vec![],
            forced_rests: 0,
            overview_sends: 0,
            overview_sends_not_sent: 0,
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![],
        };
        let value = json!({"markers": "on", "markers_off": "", "build": "exe-1-2-3-4.000000005",
            "effects": [
                {"name": "zap", "trial": "proven", "reverted": null},
                {"name": "expo", "trial": "trying", "reverted": "layer"}],
            "windows": [{"pass": "post", "output": "DP-2", "budget_ns": 1000000,
                "submissions": 30, "over": 2}],
            "blur": []});
        assert_eq!(serde_json::to_value(&effects).unwrap(), value);
        assert_eq!(decode::<super::Effects>(value).unwrap(), effects);
    }

    /// G5 (m7-plan 4.7): the users' shaders with their states, rejections, trials and the
    /// user watch's revert, and the user draws' windows; none is left out of the JSON.
    #[test]
    fn the_user_shaders_have_their_documented_json() {
        let key = "ab".repeat(32);
        let mut effects: super::Effects = decode(json!({"markers": "on", "effects": []})).unwrap();
        assert_eq!(effects.shaders, vec![]);
        effects.windows = vec![super::BudgetWindow {
            pass: "user".into(),
            output: "DP-2".into(),
            declaration: String::new(),
            budget_ns: 2_000_000,
            submissions: 40,
            over: 3,
        }];
        effects.shaders = vec![
            super::ShaderState {
                key: key.clone(),
                state: "rejected".into(),
                reason: Some("LOOP".into()),
                trial: "untried".into(),
                reverted: None,
                pipeline: None,
            },
            super::ShaderState {
                key: key.clone(),
                state: "ready".into(),
                reason: None,
                trial: "proven".into(),
                reverted: Some("user".into()),
                pipeline: None,
            },
        ];
        let value = json!({"markers": "on", "markers_off": "", "build": "", "effects": [],
            "windows": [{"pass": "user", "output": "DP-2", "budget_ns": 2000000,
                "submissions": 40, "over": 3}],
            "blur": [],
            "shaders": [
                {"key": key, "state": "rejected", "reason": "LOOP", "trial": "untried"},
                {"key": key, "state": "ready", "trial": "proven", "reverted": "user"}]});
        assert_eq!(serde_json::to_value(&effects).unwrap(), value);
        assert_eq!(decode::<super::Effects>(value).unwrap(), effects);
    }

    /// G5's WIRE (J-7231): a ready shader tells whether its pipeline is built or pending;
    /// left out of the JSON otherwise (and from an older kokeWM).
    #[test]
    fn a_ready_shader_tells_its_pipeline() {
        let key = "cd".repeat(32);
        let value = json!({"key": key, "state": "ready", "trial": "trying",
            "pipeline": "pending"});
        let shader: super::ShaderState = decode(value.clone()).unwrap();
        assert_eq!(shader.pipeline.as_deref(), Some("pending"));
        assert_eq!(serde_json::to_value(&shader).unwrap(), value);
        let older: super::ShaderState =
            decode(json!({"key": key, "state": "checking", "trial": "untried"})).unwrap();
        assert_eq!(older.pipeline, None);
        assert!(
            serde_json::to_value(&older)
                .unwrap()
                .get("pipeline")
                .is_none()
        );
    }

    /// m7-plan 4.11: the CPU watch's stops and windows.
    #[test]
    fn the_cpu_watchs_stops_and_windows_have_their_documented_json() {
        let effects = super::Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: String::new(),
            effects: vec![],
            windows: vec![super::BudgetWindow {
                pass: "cpu".into(),
                output: String::new(),
                declaration: "effect 3 r2".into(),
                budget_ns: 50_000,
                submissions: 40,
                over: 24,
            }],
            blur: vec![],
            stopped: vec![super::StoppedDeclaration {
                kind: "effect".into(),
                id: 3,
                revision: 2,
                reason: "cpu".into(),
                median_ns: 61_000,
                longest_ns: 90_000,
                stands_for: None,
            }],
            source: String::new(),
            copy: None,
            simulation_source: String::new(),
            simulations: vec![],
            forced_rests: 0,
            overview_sends: 0,
            overview_sends_not_sent: 0,
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![],
        };
        let value = json!({"markers": "on", "markers_off": "", "build": "", "effects": [],
            "windows": [{"pass": "cpu", "output": "", "declaration": "effect 3 r2",
                "budget_ns": 50000, "submissions": 40, "over": 24}],
            "blur": [],
            "stopped": [{"kind": "effect", "id": 3, "revision": 2, "reason": "cpu",
                "median_ns": 61000, "longest_ns": 90000}]});
        assert_eq!(serde_json::to_value(&effects).unwrap(), value);
        assert_eq!(decode::<super::Effects>(value).unwrap(), effects);
    }

    /// AU-2 (m7-plan 4.8, 4.11): where the effects come from, kokeWM's declared copy, and the
    /// built-in a stopped default effect stands for; a kokeWM before them tells none.
    #[test]
    fn effects_tell_their_source_the_copy_and_a_stopped_default_effect() {
        let effects = super::Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: String::new(),
            effects: vec![],
            windows: vec![],
            blur: vec![],
            stopped: vec![super::StoppedDeclaration {
                kind: "effect".into(),
                id: 5,
                revision: 1,
                reason: "cpu".into(),
                median_ns: 61_000,
                longest_ns: 90_000,
                stands_for: Some("slide".into()),
            }],
            source: "default".into(),
            copy: Some(super::DeclaredCopy {
                disabled: false,
                bytes: 4096,
                writes: 3,
                unusable: 1,
                too_large: 0,
                failed: 2,
            }),
            simulation_source: String::new(),
            simulations: vec![],
            forced_rests: 0,
            overview_sends: 0,
            overview_sends_not_sent: 0,
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![],
        };
        let value = json!({"markers": "on", "markers_off": "", "build": "", "effects": [],
            "windows": [], "blur": [],
            "stopped": [{"kind": "effect", "id": 5, "revision": 1, "reason": "cpu",
                "median_ns": 61000, "longest_ns": 90000, "stands_for": "slide"}],
            "source": "default",
            "copy": {"disabled": false, "bytes": 4096, "writes": 3, "unusable": 1,
                "too_large": 0, "failed": 2}});
        assert_eq!(serde_json::to_value(&effects).unwrap(), value);
        assert_eq!(decode::<super::Effects>(value).unwrap(), effects);
        let older = json!({"markers": "on", "effects": [],
            "stopped": [{"kind": "effect", "id": 5, "revision": 1, "reason": "cpu",
                "median_ns": 61000, "longest_ns": 90000}]});
        let older = decode::<super::Effects>(older).unwrap();
        assert_eq!((older.source.as_str(), older.copy), ("", None));
        assert_eq!(older.stopped[0].stands_for, None);
    }

    /// AU-3: a simulation whose every rule config.toml turns off names the value that does
    /// it; a kokeWM before it tells none.
    #[test]
    fn a_simulation_tells_the_config_value_that_turns_it_off() {
        let state = super::SimulationState {
            id: 1,
            revision: 1,
            default_package: true,
            stopped: None,
            off_by_config: Some("effects.wobbly.enabled".into()),
        };
        let value = json!({"id": 1, "revision": 1, "default_package": true,
            "off_by_config": "effects.wobbly.enabled"});
        assert_eq!(serde_json::to_value(&state).unwrap(), value);
        assert_eq!(decode::<super::SimulationState>(value).unwrap(), state);
        let older = json!({"id": 1, "revision": 1, "default_package": true});
        assert_eq!(
            decode::<super::SimulationState>(older)
                .unwrap()
                .off_by_config,
            None
        );
    }

    /// m7-plan 4.6 (O1, O3): the declared overview modes, where they come from, each with its
    /// revision, source, draw paths, refusal, stop and where it is open; left out when there is
    /// none, and none from a kokeWM before them.
    #[test]
    fn effects_tell_the_declared_overview_modes() {
        let effects = super::Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: String::new(),
            effects: vec![],
            windows: vec![],
            blur: vec![],
            stopped: vec![],
            source: String::new(),
            copy: None,
            simulation_source: String::new(),
            simulations: vec![],
            forced_rests: 0,
            overview_sends: 0,
            overview_sends_not_sent: 0,
            overview_source: "declared".into(),
            overviews: vec![
                super::OverviewModeState {
                    id: 1,
                    revision: Some(2),
                    default_package: true,
                    source: "group_row".into(),
                    draw_paths: vec!["cube".into()],
                    refused: None,
                    stopped: Some("cpu".into()),
                    open: None,
                },
                super::OverviewModeState {
                    id: 3,
                    revision: Some(1),
                    default_package: false,
                    source: "output_windows".into(),
                    draw_paths: vec!["switcher".into()],
                    refused: None,
                    stopped: None,
                    open: Some(super::OverviewModeOpen {
                        output: "DP-2".into(),
                        phase: "active".into(),
                    }),
                },
                super::OverviewModeState {
                    id: 7,
                    revision: None,
                    default_package: false,
                    source: String::new(),
                    draw_paths: vec![],
                    refused: Some("the frame program costs 9000 units".into()),
                    stopped: None,
                    open: None,
                },
            ],
            shaders: vec![],
        };
        let value = json!({"markers": "on", "markers_off": "", "build": "", "effects": [],
            "windows": [], "blur": [], "overview_source": "declared", "overviews": [
                {"id": 1, "revision": 2, "default_package": true, "source": "group_row",
                    "draw_paths": ["cube"], "stopped": "cpu"},
                {"id": 3, "revision": 1, "default_package": false, "source": "output_windows",
                    "draw_paths": ["switcher"], "open": {"output": "DP-2", "phase": "active"}},
                {"id": 7, "default_package": false,
                    "refused": "the frame program costs 9000 units"}]});
        assert_eq!(serde_json::to_value(&effects).unwrap(), value);
        assert_eq!(decode::<super::Effects>(value).unwrap(), effects);
        let older = json!({"markers": "on", "effects": []});
        let older = decode::<super::Effects>(older).unwrap();
        assert_eq!(
            (older.overview_source.as_str(), older.overviews),
            ("", vec![])
        );
    }

    /// m7-plan 4.11 (J-6520): the simulations' forced rests, left out at 0; a kokeWM before
    /// them tells 0.
    #[test]
    fn effects_tell_the_simulations_forced_rests() {
        let mut effects = super::Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: String::new(),
            effects: vec![],
            windows: vec![],
            blur: vec![],
            stopped: vec![],
            source: String::new(),
            copy: None,
            simulation_source: "default".into(),
            simulations: vec![],
            forced_rests: 3,
            overview_sends: 0,
            overview_sends_not_sent: 0,
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![],
        };
        let value = json!({"markers": "on", "markers_off": "", "build": "", "effects": [],
            "windows": [], "blur": [], "simulation_source": "default", "forced_rests": 3});
        assert_eq!(serde_json::to_value(&effects).unwrap(), value);
        assert_eq!(decode::<super::Effects>(value).unwrap(), effects);
        effects.forced_rests = 0;
        let value = serde_json::to_value(&effects).unwrap();
        assert_eq!(value.get("forced_rests"), None);
        let older = json!({"markers": "on", "effects": []});
        assert_eq!(decode::<super::Effects>(older).unwrap().forced_rests, 0);
    }

    /// m6-plan 4.3a "ぼかしの落とし" (U8's BlurGuard) and 4.12's content cache: each output's
    /// blur, what it does now and why, and how often its glasses blurred and reused; a
    /// kokeWM before M6 tells none.
    #[test]
    fn effects_tell_each_outputs_blur() {
        let blur = vec![
            super::OutputBlur {
                output: "DP-2".into(),
                state: "fallback".into(),
                reason: Some("overrun".into()),
                cooling_left_ms: Some(7250),
                next_cooling_ms: 20_000,
                blurs: 120,
                reuses: 3400,
                batches: 30,
                past_area: 0,
                past_area_total: 0,
                past_area_kept: 0,
                mapped: 0,
                mapped_total: 0,
            },
            super::OutputBlur {
                output: "DP-4".into(),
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
        ];
        let value = json!([
            {"output": "DP-2", "state": "fallback", "reason": "overrun", "cooling_left_ms": 7250,
             "next_cooling_ms": 20000, "blurs": 120, "reuses": 3400, "batches": 30},
            {"output": "DP-4", "state": "enabled", "reason": null, "cooling_left_ms": null,
             "next_cooling_ms": 10000, "blurs": 0, "reuses": 0, "batches": 0}]);
        assert_eq!(serde_json::to_value(&blur).unwrap(), value);
        assert_eq!(decode::<Vec<super::OutputBlur>>(value).unwrap(), blur);
        let older = json!({"markers": "on", "effects": []});
        assert_eq!(decode::<super::Effects>(older).unwrap().blur, []);
    }

    /// Judgment-log 131 (m6-plan 4.11's blur area): an output's glasses that drew their tint
    /// alone past its blur area, in its latest frame and in the session; 0 is left out of the
    /// JSON (an older kokectl reads what it read), and a kokeWM before them tells 0.
    #[test]
    fn an_outputs_blur_tells_its_glasses_past_the_area() {
        let mut blur = super::OutputBlur {
            output: "DP-2".into(),
            state: "enabled".into(),
            reason: None,
            cooling_left_ms: None,
            next_cooling_ms: 10_000,
            blurs: 120,
            reuses: 3400,
            batches: 30,
            past_area: 2,
            past_area_total: 840,
            past_area_kept: 0,
            mapped: 0,
            mapped_total: 0,
        };
        let value = json!({"output": "DP-2", "state": "enabled", "reason": null,
            "cooling_left_ms": null, "next_cooling_ms": 10000, "blurs": 120, "reuses": 3400,
            "batches": 30, "past_area": 2, "past_area_total": 840});
        assert_eq!(serde_json::to_value(&blur).unwrap(), value);
        assert_eq!(decode::<super::OutputBlur>(value).unwrap(), blur);
        blur.past_area = 0;
        blur.past_area_total = 0;
        let value = serde_json::to_value(&blur).unwrap();
        assert_eq!(value.get("past_area"), None, "{value}");
        assert_eq!(value.get("past_area_total"), None, "{value}");
        let older = json!({"output": "DP-2", "state": "enabled", "next_cooling_ms": 10000,
            "blurs": 120, "reuses": 3400, "batches": 30});
        assert_eq!(decode::<super::OutputBlur>(older).unwrap(), blur);
    }

    /// Judgment-log 134 (J-10057): an output's glasses past its blur area that drew the blur
    /// the output kept of them are told apart from those that drew their tint alone, as an
    /// additive field (the protocol's version stays): a kokeWM before it tells 0, 0 is left out
    /// of the JSON, and a count goes there and back.
    #[test]
    fn output_blur_past_area_kept_is_additive() {
        assert_eq!(crate::PROTOCOL_VERSION, 1);
        let older = json!({"output": "DP-2", "state": "enabled", "next_cooling_ms": 10000,
            "blurs": 120, "reuses": 3400, "batches": 30, "past_area": 1,
            "past_area_total": 7});
        let mut blur = decode::<super::OutputBlur>(older).unwrap();
        assert_eq!(blur.past_area_kept, 0);
        assert_eq!((blur.past_area, blur.past_area_total), (1, 7));
        let value = serde_json::to_value(&blur).unwrap();
        assert_eq!(value.get("past_area_kept"), None, "{value}");
        blur.past_area_kept = 3;
        let value = serde_json::to_value(&blur).unwrap();
        assert_eq!(value.get("past_area_kept"), Some(&json!(3)), "{value}");
        assert_eq!(decode::<super::OutputBlur>(value).unwrap(), blur);
    }

    /// Judgment-log 136 (J-10237): an output's glasses that blurred where an effect draws their
    /// windows mapped, in its latest frame and in the session, are additive fields (the
    /// protocol's version stays): a kokeWM before them tells 0, 0 is left out of the JSON, and
    /// counts go there and back.
    #[test]
    fn output_blur_mapped_is_additive() {
        assert_eq!(crate::PROTOCOL_VERSION, 1);
        let older = json!({"output": "DP-2", "state": "enabled", "next_cooling_ms": 10000,
            "blurs": 120, "reuses": 3400, "batches": 30, "past_area_kept": 2});
        let mut blur = decode::<super::OutputBlur>(older).unwrap();
        assert_eq!((blur.mapped, blur.mapped_total), (0, 0));
        assert_eq!(blur.past_area_kept, 2);
        let value = serde_json::to_value(&blur).unwrap();
        assert_eq!(value.get("mapped"), None, "{value}");
        assert_eq!(value.get("mapped_total"), None, "{value}");
        blur.mapped = 2;
        blur.mapped_total = 61;
        let value = serde_json::to_value(&blur).unwrap();
        assert_eq!(value.get("mapped"), Some(&json!(2)), "{value}");
        assert_eq!(value.get("mapped_total"), Some(&json!(61)), "{value}");
        assert_eq!(decode::<super::OutputBlur>(value).unwrap(), blur);
    }

    /// m6-plan 3 の 49 (`kokectl debug ui`): the decorations' counts by name, and each mapped
    /// toplevel's decoration (never its title: the text form names it by its length).
    #[test]
    fn ui_has_its_documented_json() {
        let ui = super::Ui {
            counts: vec![super::UiCount {
                name: "nodes".into(),
                value: 7,
            }],
            windows: vec![
                super::UiWindow {
                    id: "6e3f".into(),
                    app_id: "foot".into(),
                    shows: "decorated".into(),
                    revision: Some(12),
                    insets: super::UiInsets {
                        top: 28,
                        right: 3,
                        bottom: 3,
                        left: 3,
                    },
                    nodes: 7,
                    text: Some("# layout\n".into()),
                    text_next: Some(9),
                },
                super::UiWindow {
                    id: "7a01".into(),
                    app_id: "mpv".into(),
                    shows: "bare".into(),
                    revision: None,
                    insets: super::UiInsets::default(),
                    nodes: 0,
                    text: None,
                    text_next: None,
                },
            ],
        };
        let value = json!({"counts": [{"name": "nodes", "value": 7}], "windows": [
            {"id": "6e3f", "app_id": "foot", "shows": "decorated", "revision": 12,
             "insets": {"top": 28, "right": 3, "bottom": 3, "left": 3}, "nodes": 7,
             "text": "# layout\n", "text_next": 9},
            {"id": "7a01", "app_id": "mpv", "shows": "bare", "revision": null,
             "insets": {"top": 0, "right": 0, "bottom": 0, "left": 0}, "nodes": 0,
             "text": null}]});
        assert_eq!(serde_json::to_value(&ui).unwrap(), value);
        assert_eq!(decode::<super::Ui>(value).unwrap(), ui);
    }

    /// m6-plan I4: the toplevels as a subscriber's `toplevels` with where they are, and the
    /// workspaces with their groups' identifiers.
    #[test]
    fn toplevel_and_workspace_lists_have_their_documented_json() {
        let toplevel = |geometry, workspace| super::ToplevelList {
            toplevels: vec![super::ListedToplevel {
                info: crate::event::ToplevelInfo {
                    id: "6e3f".into(),
                    app_id: "foot".into(),
                    output: Some("DP-2".into()),
                    state: vec!["activated".into()],
                },
                geometry,
                workspace,
            }],
        };
        let toplevels = toplevel(
            Some(super::Geometry {
                x: -10.5,
                y: 20.0,
                width: 800.0,
                height: 600.0,
            }),
            Some(2),
        );
        let value = json!({"toplevels": [{"id": "6e3f", "app_id": "foot", "output": "DP-2",
            "state": ["activated"],
            "geometry": {"x": -10.5, "y": 20.0, "width": 800.0, "height": 600.0},
            "workspace": 2}]});
        assert_eq!(serde_json::to_value(&toplevels).unwrap(), value);
        assert_eq!(decode::<super::ToplevelList>(value).unwrap(), toplevels);
        // An older kokeWM's.
        let value = json!({"toplevels": [{"id": "6e3f", "app_id": "foot", "output": "DP-2",
            "state": ["activated"]}]});
        assert_eq!(
            decode::<super::ToplevelList>(value).unwrap(),
            toplevel(None, None)
        );

        let workspaces = super::Workspaces {
            workspaces: vec![
                super::Workspace {
                    id: 2,
                    name: "2,1".into(),
                    output: Some("DP-2".into()),
                    coordinates: Some([1, 0]),
                    active: true,
                },
                super::Workspace {
                    id: 13,
                    name: "13".into(),
                    output: None,
                    coordinates: None,
                    active: false,
                },
            ],
        };
        let value = json!({"workspaces": [
            {"id": 2, "name": "2,1", "output": "DP-2", "coordinates": [1, 0], "active": true},
            {"id": 13, "name": "13", "output": null, "coordinates": null, "active": false}]});
        assert_eq!(serde_json::to_value(&workspaces).unwrap(), value);
        assert_eq!(decode::<super::Workspaces>(value).unwrap(), workspaces);
    }

    /// ADR-051: what each switchable share shows.
    #[test]
    fn switchable_shares_have_their_documented_json() {
        use super::SwitchableShare::{Nothing, Output, Window};

        let shares = super::SwitchableShares {
            shares: vec![Nothing, Window("6e3f".into()), Output("DP-2".into())],
        };
        let value = json!({"shares": ["nothing", {"window": "6e3f"}, {"output": "DP-2"}]});
        assert_eq!(serde_json::to_value(&shares).unwrap(), value);
        assert_eq!(decode::<super::SwitchableShares>(value).unwrap(), shares);
    }

    /// m3-plan C4: the capture sessions with what they capture, who (the client's pid and
    /// executable, never a title), how, and their counts.
    #[test]
    fn captures_have_their_documented_json() {
        let captures = super::Captures {
            sessions: vec![super::CaptureSession {
                id: 3,
                source: "toplevel".into(),
                target: "9f3a01c2.5".into(),
                sink: "image-copy".into(),
                pid: Some(4242),
                exe: "/usr/bin/grim".into(),
                cursor: "hidden".into(),
                width: 96,
                height: 72,
                path: "shm".into(),
                interval_ns: None,
                frames: 7,
                missed: 1,
                late: 2,
                hdr_clipped: 0,
                hdr_tonemapped_frames: 5,
            }],
            buffer_bytes: 27648,
        };
        let value = json!({"sessions": [{"id": 3, "source": "toplevel", "target": "9f3a01c2.5",
            "sink": "image-copy", "pid": 4242, "exe": "/usr/bin/grim", "cursor": "hidden",
            "width": 96, "height": 72, "path": "shm", "interval_ns": null, "frames": 7,
            "missed": 1, "late": 2, "hdr_clipped": 0, "hdr_tonemapped_frames": 5}],
            "buffer_bytes": 27648});
        assert_eq!(serde_json::to_value(&captures).unwrap(), value);
        assert_eq!(decode::<super::Captures>(value).unwrap(), captures);
        // M3's answer, without the tone-mapped frames.
        let older = json!({"sessions": [{"id": 3, "source": "toplevel", "target": "9f3a01c2.5",
            "sink": "image-copy", "pid": 4242, "exe": "/usr/bin/grim", "cursor": "hidden",
            "width": 96, "height": 72, "path": "shm", "interval_ns": null, "frames": 7,
            "missed": 1, "late": 2, "hdr_clipped": 0}], "buffer_bytes": 27648});
        let read = decode::<super::Captures>(older).unwrap();
        assert_eq!(read.sessions[0].hdr_tonemapped_frames, 0);
    }

    /// m5b-plan 7.1 s10-mpv, 7.2 s10-yuv (J-3182): each surface's color, never a title.
    #[test]
    fn surfaces_have_their_documented_json() {
        let bt2020 = super::Chromaticities {
            red: [0.708, 0.292],
            green: [0.17, 0.797],
            blue: [0.131, 0.046],
            white: [0.3127, 0.329],
        };
        let surfaces = super::Surfaces {
            surfaces: vec![
                super::SurfaceColor {
                    toplevel: "9f3a01c2.5".into(),
                    app_id: "mpv".into(),
                    role: "subsurface".into(),
                    format: Some("P010".into()),
                    modifier: Some(0x0100_0000_0000_0009),
                    modifier_name: Some("I915_4_TILED".into()),
                    description: Some(super::SurfaceDescription {
                        tf: "st2084_pq".into(),
                        primaries_named: Some("bt2020".into()),
                        primaries: bt2020,
                        luminance: super::SignalLuminance {
                            min: 0.005,
                            max: 10000.0,
                            reference: 203.0,
                        },
                        mastering_primaries: Some(bt2020),
                        mastering_luminance: Some(super::TargetLuminance {
                            min: 0.005,
                            max: 1000.0,
                        }),
                        max_cll: Some(1000.0),
                        max_fall: None,
                    }),
                    representation: super::SurfaceRepresentation {
                        alpha: "premultiplied_electrical".into(),
                        coefficients: Some("bt2020".into()),
                        range: Some("limited".into()),
                        chroma_location: Some("type_2".into()),
                    },
                    decoded: true,
                    scanout: "composited:format".into(),
                },
                super::SurfaceColor {
                    toplevel: "9f3a01c2.5".into(),
                    app_id: "mpv".into(),
                    role: "toplevel".into(),
                    format: None,
                    modifier: None,
                    modifier_name: None,
                    description: None,
                    representation: super::SurfaceRepresentation {
                        alpha: "premultiplied_electrical".into(),
                        coefficients: None,
                        range: None,
                        chroma_location: None,
                    },
                    decoded: false,
                    scanout: "no-buffer".into(),
                },
            ],
        };
        let xy = json!({"red": [0.708, 0.292], "green": [0.17, 0.797], "blue": [0.131, 0.046],
            "white": [0.3127, 0.329]});
        let value = json!({"surfaces": [
            {"toplevel": "9f3a01c2.5", "app_id": "mpv", "role": "subsurface", "format": "P010",
             "modifier": 0x0100_0000_0000_0009_u64, "modifier_name": "I915_4_TILED",
             "description": {"tf": "st2084_pq", "primaries_named": "bt2020", "primaries": xy,
                "luminance": {"min": 0.005, "max": 10000.0, "reference": 203.0},
                "mastering_primaries": xy, "mastering_luminance": {"min": 0.005, "max": 1000.0},
                "max_cll": 1000.0, "max_fall": null},
             "representation": {"alpha": "premultiplied_electrical", "coefficients": "bt2020",
                "range": "limited", "chroma_location": "type_2"},
             "decoded": true, "scanout": "composited:format"},
            {"toplevel": "9f3a01c2.5", "app_id": "mpv", "role": "toplevel", "format": null,
             "modifier": null, "modifier_name": null, "description": null,
             "representation": {"alpha": "premultiplied_electrical", "coefficients": null,
                "range": null, "chroma_location": null},
             "decoded": false, "scanout": "no-buffer"}]});
        assert_eq!(serde_json::to_value(&surfaces).unwrap(), value);
        assert_eq!(decode::<super::Surfaces>(value).unwrap(), surfaces);
    }

    #[test]
    fn tested_outputs_have_their_documented_json() {
        let tested = super::TestedOutputs {
            outputs: vec![super::TestedOutput {
                name: "DP-2".into(),
                mode: super::Mode {
                    width: 3840,
                    height: 2160,
                    refresh_mhz: Some(143_998),
                },
                hdr: true,
                format: "XR30".into(),
                modifier: 0x0100_0000_0000_0009,
            }],
        };
        let value = json!({"outputs": [{"name": "DP-2",
            "mode": {"width": 3840, "height": 2160, "refresh_mhz": 143_998}, "hdr": true,
            "format": "XR30", "modifier": 0x0100_0000_0000_0009_u64}]});
        assert_eq!(serde_json::to_value(&tested).unwrap(), value);
        assert_eq!(decode::<super::TestedOutputs>(value).unwrap(), tested);
    }

    #[test]
    fn output_statuses_have_their_documented_json() {
        let statuses = super::OutputStatuses {
            outputs: vec![super::OutputStatus {
                name: "DP-2".into(),
                vrr: super::VrrStatus {
                    mode: "on-demand".into(),
                    unsupported: None,
                    range: Some("48-160 Hz from edid-1.4".into()),
                    wanted: true,
                    applied: Some(true),
                    engaged: Some("fullscreen".into()),
                    needs_modeset: false,
                },
            }],
            unchecked_client_formats: vec![super::ClientFormatPair {
                format: "XR30".into(),
                modifier: 0,
            }],
        };
        let value = json!({"outputs": [{"name": "DP-2", "vrr": {"mode": "on-demand",
            "unsupported": null, "range": "48-160 Hz from edid-1.4", "wanted": true,
            "applied": true, "engaged": "fullscreen", "needs_modeset": false}}],
            "unchecked_client_formats": [{"format": "XR30", "modifier": 0}]});
        assert_eq!(serde_json::to_value(&statuses).unwrap(), value);
        assert_eq!(decode::<super::OutputStatuses>(value).unwrap(), statuses);
    }

    /// An answer of a kokeWM that lists no unchecked client format (an older one) reads as
    /// none.
    #[test]
    fn output_statuses_without_unchecked_client_formats_have_none() {
        let value = json!({"outputs": []});
        let statuses = decode::<super::OutputStatuses>(value).unwrap();
        assert!(statuses.unchecked_client_formats.is_empty());
    }

    #[test]
    fn toplevels_have_their_documented_json() {
        let toplevels = super::Toplevels {
            toplevels: vec![super::Toplevel {
                id: "9f3a01c2.5".into(),
                app_id: "foot".into(),
                content_type: "game".into(),
            }],
        };
        let value = json!({"toplevels": [{"id": "9f3a01c2.5", "app_id": "foot",
            "content_type": "game"}]});
        assert_eq!(serde_json::to_value(&toplevels).unwrap(), value);
        assert_eq!(decode::<super::Toplevels>(value).unwrap(), toplevels);
        let older = json!({"toplevels": [{"id": "9f3a01c2.5", "app_id": "foot"}]});
        assert_eq!(
            decode::<super::Toplevels>(older).unwrap().toplevels[0].content_type,
            "none"
        );
    }

    /// Judgment-log 149.6 (M8, the window screenshot): a ticket names the shot; its status is
    /// pending, or where its picture was written with its size, scale and look (an undressed
    /// shot says why). A failure is the request's error, not a state. A reader skips the
    /// fields it does not know.
    #[test]
    fn screenshot_tickets_and_statuses_have_their_documented_json() {
        let ticket = super::ScreenshotTicket {
            ticket: "shot-00000000deadbeef".into(),
        };
        let value = json!({"ticket": "shot-00000000deadbeef"});
        assert_eq!(serde_json::to_value(&ticket).unwrap(), value);
        assert_eq!(decode::<super::ScreenshotTicket>(value).unwrap(), ticket);

        let pending = json!({"state": "pending"});
        assert_eq!(
            serde_json::to_value(super::ScreenshotStatus::Pending).unwrap(),
            pending
        );
        assert_eq!(
            decode::<super::ScreenshotStatus>(pending).unwrap(),
            super::ScreenshotStatus::Pending
        );

        let path = "/run/user/1000/kokewm-wayland-1-shots/shot-00000000deadbeef.png";
        let dressed = super::ScreenshotStatus::Written {
            path: path.into(),
            width: 1284,
            height: 902,
            scale: 1.5,
            dressed: true,
            undressed: None,
            ready: true,
        };
        let value = json!({"state": "written", "path": path, "width": 1284, "height": 902,
            "scale": 1.5, "dressed": true, "ready": true});
        assert_eq!(serde_json::to_value(&dressed).unwrap(), value);
        assert_eq!(decode::<super::ScreenshotStatus>(value).unwrap(), dressed);

        let undressed = super::ScreenshotStatus::Written {
            path: path.into(),
            width: 640,
            height: 480,
            scale: 1.0,
            dressed: false,
            undressed: Some("kokeWM draws no decoration for it".into()),
            ready: false,
        };
        let value = json!({"state": "written", "path": path, "width": 640, "height": 480,
            "scale": 1.0, "dressed": false, "undressed": "kokeWM draws no decoration for it",
            "ready": false});
        assert_eq!(serde_json::to_value(&undressed).unwrap(), value);
        assert_eq!(decode::<super::ScreenshotStatus>(value).unwrap(), undressed);

        assert!(
            decode::<super::ScreenshotStatus>(json!({"state": "failed", "reason": "gone"}))
                .is_err(),
            "a failure is not a state"
        );
        let later = json!({"state": "pending", "queued": 2});
        assert_eq!(
            decode::<super::ScreenshotStatus>(later).unwrap(),
            super::ScreenshotStatus::Pending
        );
        let later = json!({"state": "written", "path": path, "width": 1284, "height": 902,
            "scale": 1.5, "dressed": true, "ready": true, "format": "png"});
        assert_eq!(decode::<super::ScreenshotStatus>(later).unwrap(), dressed);
    }

    #[test]
    fn payloads_have_their_documented_json() {
        let version = Version {
            compositor: "0.1.0".into(),
            protocol: 1,
        };
        assert_eq!(
            serde_json::to_value(&version).unwrap(),
            json!({"compositor": "0.1.0", "protocol": 1})
        );
        let census = Census {
            kinds: vec![CensusKind {
                name: "surfaces".into(),
                count: 3,
                bytes: 0,
            }],
        };
        assert_eq!(
            serde_json::to_value(&census).unwrap(),
            json!({"kinds": [{"name": "surfaces", "count": 3, "bytes": 0}]})
        );
        let outputs = Outputs {
            outputs: vec![dp2()],
            mirrors: vec![],
        };
        assert_eq!(
            serde_json::to_value(&outputs).unwrap(),
            json!({"outputs": [{
                "name": "DP-2", "make": "Maker", "model": "27M2V", "serial": "",
                "mode": {"width": 3840, "height": 2160, "refresh_mhz": 143998},
                "scale": 1.5, "transform": "normal",
                "x": 1920, "y": 0, "width": 2560, "height": 1440,
                "hdr": true, "sdr_white": 203.0, "virtual": false
            }], "mirrors": []})
        );
    }

    #[test]
    fn mirrors_have_their_documented_json() {
        for (source, told) in [(Some("DP-2"), json!("DP-2")), (None, json!(null))] {
            let outputs = Outputs {
                outputs: vec![],
                mirrors: vec![hdmi1(source)],
            };
            let value = serde_json::to_value(&outputs).unwrap();
            assert_eq!(
                value,
                json!({"outputs": [], "mirrors": [{
                    "name": "HDMI-A-1", "make": "Maker", "model": "Projector", "serial": "",
                    "mode": {"width": 1920, "height": 1080, "refresh_mhz": 60000},
                    "transform": "180", "hdr": false, "source": told
                }]})
            );
            assert_eq!(decode::<Outputs>(value).unwrap(), outputs);
        }
    }

    #[test]
    fn outputs_without_their_mirrors_have_none() {
        let value = json!({"outputs": [serde_json::to_value(dp2()).unwrap()]});
        assert_eq!(
            decode::<Outputs>(value).unwrap(),
            Outputs {
                outputs: vec![dp2()],
                mirrors: vec![],
            }
        );
    }

    /// The reply of a kokeWM without virtual outputs tells of none.
    #[test]
    fn an_output_not_said_to_be_virtual_has_a_monitor() {
        let mut value = serde_json::to_value(dp2()).unwrap();
        assert_eq!(
            value.as_object_mut().unwrap().remove("virtual"),
            Some(json!(false))
        );
        assert!(!decode::<Output>(value.clone()).unwrap().is_virtual);
        value["virtual"] = json!(true);
        assert!(decode::<Output>(value).unwrap().is_virtual);
    }

    /// The reply of a kokeWM that told no HDR state reads as SDR.
    #[test]
    fn an_output_without_its_hdr_state_shows_sdr() {
        let mut value = serde_json::to_value(dp2()).unwrap();
        let fields = value.as_object_mut().unwrap();
        fields.remove("hdr");
        fields.remove("sdr_white");
        let output: Output = decode(value).unwrap();
        assert!(!output.hdr);
        assert_eq!(output.sdr_white, None);
    }

    #[test]
    fn decode_reads_a_payload_and_ignores_fields_it_does_not_know() {
        let value = json!({"compositor": "0.2.0", "protocol": 2, "build": "abc"});
        assert_eq!(
            decode::<Version>(value).unwrap(),
            Version {
                compositor: "0.2.0".into(),
                protocol: 2
            }
        );
        let outputs = serde_json::to_value(Outputs {
            outputs: vec![dp2()],
            mirrors: vec![],
        })
        .unwrap();
        assert_eq!(decode::<Outputs>(outputs).unwrap().outputs, [dp2()]);
    }

    #[test]
    fn decode_refuses_a_payload_of_another_shape() {
        assert!(matches!(
            decode::<Version>(json!({"kinds": []})),
            Err(IpcError::Malformed(_))
        ));
        assert!(matches!(
            decode::<Census>(json!(null)),
            Err(IpcError::Malformed(_))
        ));
    }
}

#[cfg(test)]
mod timing_tests {
    use super::{FlipState, FrameTime, decode};
    use serde_json::json;

    #[test]
    fn newer_flip_states_preserve_the_rest_of_the_sample() {
        let value = json!({"frame":3, "t_render_ns":11, "gpu":{"state":"no_work"},
            "timing":{"state":"newer_state", "t_submit_ns":13, "render_to_submit_ns":2}});
        let timing = decode::<FrameTime>(value).unwrap().timing.unwrap();
        assert_eq!(timing.render_to_submit_ns, Some(2));
        assert_eq!(serde_json::to_value(timing.state).unwrap(), "unknown");
    }

    #[test]
    fn timing_is_optional_and_retains_signed_deviation() {
        let mut value = json!({"frame": 3, "t_render_ns": 11, "gpu": {"state":"no_work"}});
        assert!(decode::<FrameTime>(value.clone()).unwrap().timing.is_none());
        value["timing"] = json!({
            "state":"measured", "t_client_commit_ns":10, "t_submit_ns":13,
            "commit_to_submit_ns":3, "render_to_submit_ns":2,
            "t_flip_ns":17, "submit_to_flip_ns":4, "interval_ns":9,
            "target_deviation_ns":-2, "vrr":false
        });
        let frame: FrameTime = decode(value.clone()).unwrap();
        assert_eq!(frame.timing.as_ref().unwrap().state, FlipState::Measured);
        assert_eq!(serde_json::to_value(frame).unwrap(), value);
    }

    #[test]
    fn async_submission_roundtrips_missing_and_unfamiliar_reasons() {
        let mut payload = json!({
            "frame": 42, "armed_async": true, "requested_async": false,
            "async_flip": false, "requested": 10, "accepted": 9
        });
        let old = decode::<super::AsyncSubmission>(payload.clone()).unwrap();
        assert_eq!(serde_json::to_value(old).unwrap(), payload);

        for reason in ["unsupported_modifier", "future_reason"] {
            payload["reason"] = json!(reason);
            let submission = decode::<super::AsyncSubmission>(payload.clone()).unwrap();
            assert_eq!(serde_json::to_value(submission).unwrap(), payload);
        }
    }

    #[test]
    fn vrr_diagnostics_roundtrip_separates_measured_and_estimated_without_photon() {
        let diag = super::VrrDiagnostics {
            outputs: vec![super::OutputVrrDiagnostics {
                name: "DP-2".into(),
                vrr_applied: true,
                vrr_range_mhz: Some([48_000, 144_000]),
                toggle_without_modeset: Some(true),
                async_active: false,
                async_submission: Some(super::AsyncSubmission {
                    frame: 42,
                    armed_async: true,
                    requested_async: true,
                    async_flip: false,
                    reason: Some("sync_fallback".into()),
                    requested: 10,
                    accepted: 9,
                }),
                limiter: super::VrrLimiterDiagnostics {
                    enabled: true,
                    active: true,
                    effective_cap_mhz: Some(141_000),
                    headroom_mhz: 3_000,
                    inactive_reason: None,
                    holds: 5,
                    deadline_error: super::DeadlineErrorMetrics {
                        kind: "measured".into(),
                        origin: "limiter_deadline_error".into(),
                        unit: "ns".into(),
                        clock_domain: "CLOCK_MONOTONIC".into(),
                        samples: 5,
                        last_ns: Some(120_000),
                        min_ns: Some(-10_000),
                        max_ns: Some(250_000),
                        p95_abs_ns: Some(250_000),
                        late_samples: 4,
                        early_samples: 1,
                    },
                },
                lfc: super::VrrLfcDiagnostics {
                    compensation_enabled: true,
                    active: true,
                    evidence: "observed".into(),
                    reason: "software_repeat_observed".into(),
                    multiplier: 2,
                    driver_guarded: false,
                },
                stability: super::VrrStabilityDiagnostics {
                    mode: "clamp".into(),
                    active: true,
                    reason: "interval_swing".into(),
                    activations: 2,
                    clamped_interval_ns: Some(16_000_000),
                    suppress_vrr: false,
                },
                estimated_cadence: super::EstimatedVrrCadence {
                    kind: "estimated".into(),
                    unit: "mHz".into(),
                    fresh_scene_fps_mhz: Some(30_000),
                    flip_fps_mhz: Some(60_000),
                },
                counters: super::VrrPacingCounters {
                    fresh_frames: 100,
                    direct_scanout_fresh_frames: 80,
                    repeat_flips_scheduled: 12,
                    repeat_flips_completed: 10,
                    repeat_flips_cancelled: 2,
                    driver_guard_suppressions: 0,
                    idle_wakeups: 1,
                },
            }],
        };
        let encoded = serde_json::to_value(&diag).unwrap();
        let text = encoded.to_string();
        assert!(
            !text.contains("photon"),
            "no fabricated photon data: {text}"
        );
        assert_eq!(
            decode::<super::VrrDiagnostics>(encoded.clone()).unwrap(),
            diag
        );
        let mut legacy = encoded;
        legacy["outputs"][0]
            .as_object_mut()
            .unwrap()
            .remove("async_submission");
        let old = decode::<super::VrrDiagnostics>(legacy.clone()).unwrap();
        assert!(old.outputs[0].async_submission.is_none());
        assert_eq!(serde_json::to_value(old).unwrap(), legacy);
    }
}
