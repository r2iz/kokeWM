// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokectl prints of kokeWM's answer, for people.

mod input_devices;
mod printable;
mod shell;
mod shortcuts;
mod ui;

use std::fmt::Write as _;

use koke_ipc::reply::{
    self, Captures, Census, Chromaticities, Effects, FrameStart, FrameTime, Frames, GpuTime, Mode,
    Output, OutputColor, OutputCounts, OutputStatuses, Outputs, Scheduler, SurfaceColor,
    SurfaceDescription, Surfaces, TestedOutputs, Toplevels, Version, VrrDiagnostics, VrrStatus,
};
use koke_ipc::{IpcError, PROTOCOL_VERSION, Request, Value};

/// The text for `payload`, kokeWM's answer to `request`: a table for the requests with a
/// documented reply, nothing for `null`, and the JSON for anything else.
pub(crate) fn reply(request: &Request, payload: Value) -> Result<String, IpcError> {
    Ok(match request {
        Request::Version => version(&reply::decode(payload)?),
        Request::Outputs => outputs(&reply::decode(payload)?),
        Request::OutputStatus => output_status(&reply::decode(payload)?),
        Request::OutputColor { .. } => output_color(&reply::decode(payload)?),
        Request::OutputTest { .. } => tested(&reply::decode(payload)?),
        Request::DebugCensus => census(&reply::decode(payload)?),
        Request::DebugFrames => frames(&reply::decode(payload)?),
        Request::DebugVrr => vrr_diagnostics(&reply::decode(payload)?),
        Request::DebugSchedulerPredictive { .. } => scheduler(&reply::decode(payload)?),
        Request::DebugCapture => captures(&reply::decode(payload)?),
        Request::DebugSurfaces => surfaces(&reply::decode(payload)?),
        Request::DebugToplevels { focused } => toplevels(&reply::decode(payload)?, *focused),
        Request::DebugUi { .. } => ui::ui(&reply::decode(payload)?),
        Request::InputDevices => input_devices::input_devices(&reply::decode(payload)?),
        Request::ShortcutsList => shortcuts::shortcuts(&reply::decode(payload)?),
        Request::ToplevelList => shell::toplevels(&reply::decode(payload)?),
        Request::WorkspaceList => shell::workspaces(&reply::decode(payload)?),
        Request::ShareStatus => shell::shares(&reply::decode(payload)?),
        Request::EffectsStatus | Request::EffectsReset { .. } => effects(&reply::decode(payload)?),
        _ if payload.is_null() => String::new(),
        _ => format!("{payload}\n"),
    })
}

/// `payload`, kokeWM's answer to `request`, as one JSON line (`--json`): as it came, what a
/// newer kokeWM tells besides included, once it is understood as [`reply`] understands it.
pub(crate) fn json(request: &Request, payload: Value) -> Result<String, IpcError> {
    let line = format!("{payload}\n");
    reply(request, payload)?;
    Ok(line)
}

fn version(v: &Version) -> String {
    format!(
        "kokewm {} (protocol {})\nkokectl {} (protocol {PROTOCOL_VERSION})\n",
        v.compositor,
        v.protocol,
        env!("CARGO_PKG_VERSION")
    )
}

/// One line per output: `NAME: MODE scale S TRANSFORM at X,Y (WxH logical) COLOR MONITOR`,
/// where COLOR is `SDR` or `HDR (SDR white N)`. Then one per output that mirrors another:
/// `NAME: MODE TRANSFORM mirrors SOURCE COLOR MONITOR`, or `black (its source is away)` for
/// `mirrors SOURCE`.
fn outputs(o: &Outputs) -> String {
    let mut text = String::new();
    for output in &o.outputs {
        let Output {
            name, mode, scale, ..
        } = output;
        let _ = write!(
            text,
            "{name}: {} scale {scale} {} at {},{} ({}x{})",
            size_and_refresh(mode),
            output.transform,
            output.x,
            output.y,
            output.width,
            output.height
        );
        match (output.hdr, output.sdr_white) {
            (true, Some(white)) => {
                let _ = write!(text, " HDR (SDR white {white})");
            }
            (true, None) => text.push_str(" HDR"),
            (false, _) => text.push_str(" SDR"),
        }
        text += &monitor([&output.make, &output.model, &output.serial]);
        text.push('\n');
    }
    for mirror in &o.mirrors {
        let shows = match &mirror.source {
            Some(source) => format!("mirrors {source}"),
            None => "black (its source is away)".to_owned(),
        };
        let _ = writeln!(
            text,
            "{}: {} {} {shows} {}{}",
            mirror.name,
            size_and_refresh(&mirror.mode),
            mirror.transform,
            if mirror.hdr { "HDR" } else { "SDR" },
            monitor([&mirror.make, &mirror.model, &mirror.serial])
        );
    }
    text
}

/// A mode as `WIDTHxHEIGHT[@HZHz]`.
fn size_and_refresh(mode: &Mode) -> String {
    let refresh = mode
        .refresh_mhz
        .map(|mhz| format!("@{}Hz", f64::from(mhz) / 1000.0))
        .unwrap_or_default();
    format!("{}x{}{refresh}", mode.width, mode.height)
}

/// What is known of a monitor's maker, model and serial number, each after a space.
fn monitor(identity: [&str; 3]) -> String {
    let known = identity.into_iter().filter(|part| !part.is_empty());
    known.map(|part| format!(" {part}")).collect()
}

/// Each output's name on a line of its own (`NAME:`), then its status a line each, indented:
/// `vrr: MODE (applied: on|off|unknown, wanted: on|off[, engaged: WHY]) (range …)` and
/// `(cannot toggle without modeset: always)` where its monitor switches VRR only with a
/// modeset, or `vrr: unsupported (WHY)` for one that never runs at a variable refresh. Then,
/// if any, `client formats:` and a line `FOURCC:MODIFIER unchecked (timeout)` for each
/// client format not advertised because its start-up check did not finish.
fn output_status(s: &OutputStatuses) -> String {
    let mut text = String::new();
    for output in &s.outputs {
        let _ = writeln!(text, "{}:", output.name);
        let _ = writeln!(text, "  vrr: {}", vrr(&output.vrr));
    }
    if !s.unchecked_client_formats.is_empty() {
        text.push_str("client formats:\n");
        for pair in &s.unchecked_client_formats {
            let _ = writeln!(
                text,
                "  {}:{:#018x} unchecked (timeout)",
                pair.format, pair.modifier
            );
        }
    }
    text
}

/// The output's advertised image description: `NAME: TF, primaries NAME (R x,y G x,y B x,y
/// W x,y)`, then, indented, its luminance and reference white, and its target (the display's
/// primaries and luminance, and max_cll and max_fall if stated).
fn output_color(c: &OutputColor) -> String {
    let mut text = format!("{}: {}, primaries ", c.name, c.tf);
    if let Some(name) = &c.primaries_named {
        let _ = write!(text, "{name} ({})", xy(&c.primaries));
    } else {
        text.push_str(&xy(&c.primaries));
    }
    let l = &c.luminance;
    let _ = write!(
        text,
        "\n  luminance {}-{} cd/m2, reference white {} cd/m2\n  target: primaries {}, \
         luminance {}-{} cd/m2",
        l.min,
        l.max,
        l.reference,
        xy(&c.target_primaries),
        c.target_luminance.min,
        c.target_luminance.max
    );
    if let Some(cll) = c.target_max_cll {
        let _ = write!(text, ", max_cll {cll}");
    }
    if let Some(fall) = c.target_max_fall {
        let _ = write!(text, ", max_fall {fall}");
    }
    text.push('\n');
    text
}

/// Chromaticities as `R x,y G x,y B x,y W x,y`.
fn xy(p: &Chromaticities) -> String {
    let [r, g, b, w] = [p.red, p.green, p.blue, p.white].map(|[x, y]| format!("{x},{y}"));
    format!("R {r} G {g} B {b} W {w}")
}

/// One line per surface (`no surfaces` for none): `TOPLEVEL APP_ID ROLE:`, then its buffer
/// (`format FOURCC modifier NAME|0xHEX|-`), its description (`untagged`, or `tf TF primaries
/// NAME|xy luminance MIN-MAX white REF`, its mastering display, max_cll and max_fall if
/// stated), its representation (`alpha A coefficients C range R chroma L`, `-` for each
/// unset), `decoded` or `as-is`, and `scanout` as kokeWM judges it.
fn surfaces(s: &Surfaces) -> String {
    let mut text = String::new();
    if s.surfaces.is_empty() {
        text.push_str("no surfaces\n");
    }
    for surface in &s.surfaces {
        let _ = writeln!(text, "{}", surface_line(surface));
    }
    text
}

fn surface_line(s: &SurfaceColor) -> String {
    let unset = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".to_owned());
    let app_id = if s.app_id.is_empty() { "-" } else { &s.app_id };
    let modifier = match (&s.modifier_name, s.modifier) {
        (Some(name), _) => name.clone(),
        (None, Some(value)) => format!("{value:#x}"),
        (None, None) => "-".to_owned(),
    };
    let r = &s.representation;
    format!(
        "{} {app_id} {}: format {} modifier {modifier}; {}; alpha {} coefficients {} range {} \
         chroma {}; {}; scanout {} (SDR8 color check)",
        s.toplevel,
        s.role,
        unset(&s.format),
        s.description
            .as_ref()
            .map_or_else(|| "untagged".to_owned(), described),
        r.alpha,
        unset(&r.coefficients),
        unset(&r.range),
        unset(&r.chroma_location),
        if s.decoded { "decoded" } else { "as-is" },
        s.scanout
    )
}

fn described(d: &SurfaceDescription) -> String {
    let l = &d.luminance;
    let mut text = format!(
        "tf {} primaries {} luminance {}-{} white {}",
        d.tf,
        d.primaries_named
            .clone()
            .unwrap_or_else(|| xy(&d.primaries)),
        l.min,
        l.max,
        l.reference
    );
    if let Some(p) = &d.mastering_primaries {
        let _ = write!(text, " mastering {}", xy(p));
    }
    if let Some(m) = &d.mastering_luminance {
        let _ = write!(text, " mastering_luminance {}-{}", m.min, m.max);
    }
    if let Some(cll) = d.max_cll {
        let _ = write!(text, " max_cll {cll}");
    }
    if let Some(fall) = d.max_fall {
        let _ = write!(text, " max_fall {fall}");
    }
    text
}

fn vrr(v: &VrrStatus) -> String {
    if let Some(why) = &v.unsupported {
        return format!("unsupported ({why})");
    }
    let on_off = |on: bool| if on { "on" } else { "off" };
    let applied = v.applied.map_or("unknown", on_off);
    let mut text = format!(
        "{} (applied: {applied}, wanted: {}",
        v.mode,
        on_off(v.wanted)
    );
    if let Some(why) = &v.engaged {
        let _ = write!(text, ", engaged: {why}");
    }
    text.push(')');
    if let Some(range) = &v.range {
        let _ = write!(text, " (range {range})");
    }
    if v.needs_modeset {
        text.push_str(" (cannot toggle without modeset: always)");
    }
    text
}

/// Per-output VRR pacing diagnostics, including the last non-repeat async flip decision.
fn vrr_diagnostics(d: &VrrDiagnostics) -> String {
    let mut text = String::new();
    for output in &d.outputs {
        let range = output.vrr_range_mhz.map_or_else(
            || "none".to_owned(),
            |[min, max]| {
                format!(
                    "{:.3}-{:.3} Hz",
                    f64::from(min) / 1000.0,
                    f64::from(max) / 1000.0
                )
            },
        );
        let toggle = match output.toggle_without_modeset {
            Some(true) => "without-modeset",
            Some(false) => "needs-modeset",
            None => "unknown",
        };
        let _ = writeln!(
            text,
            "{}: vrr={} range={range} toggle={toggle} async={}",
            output.name,
            if output.vrr_applied { "on" } else { "off" },
            if output.async_active { "on" } else { "off" },
        );
        if let Some(last) = &output.async_submission {
            let _ = write!(
                text,
                "  last_non_repeat: frame={} armed_async={} requested_async={} async_flip={}",
                last.frame, last.armed_async, last.requested_async, last.async_flip,
            );
            if let Some(reason) = &last.reason {
                let _ = write!(text, " reason={reason}");
            }
            text.push('\n');
            let _ = writeln!(
                text,
                "  async_totals: requested={} accepted={}",
                last.requested, last.accepted,
            );
        } else {
            text.push_str("  last_non_repeat: async_flip=unknown\n");
        }
        let lim = &output.limiter;
        let cap = lim.effective_cap_mhz.map_or_else(
            || "-".to_owned(),
            |mhz| format!("{:.3} Hz", f64::from(mhz) / 1000.0),
        );
        let inactive = lim
            .inactive_reason
            .as_deref()
            .map_or_else(String::new, |r| format!(" ({r})"));
        let _ = writeln!(
            text,
            "  limiter: enabled={} active={} cap={cap} headroom={:.3} Hz holds={}{inactive}",
            lim.enabled,
            lim.active,
            f64::from(lim.headroom_mhz) / 1000.0,
            lim.holds,
        );
        let err = &lim.deadline_error;
        if err.samples > 0 {
            let last = err
                .last_ns
                .map_or_else(|| "-".to_owned(), |ns| format!("{ns:+} {}", err.unit));
            let p95 = err
                .p95_abs_ns
                .map_or_else(|| "-".to_owned(), |ns| format!("{ns} {}", err.unit));
            let _ = writeln!(
                text,
                "  deadline_error ({}, {}, {}): samples={} last={last} p95_abs={p95} late={} early={}",
                err.kind,
                err.origin,
                err.clock_domain,
                err.samples,
                err.late_samples,
                err.early_samples
            );
        }
        let lfc = &output.lfc;
        let _ = writeln!(
            text,
            "  lfc: active={} evidence={} reason={} multiplier={}x compensation={} driver_guarded={}",
            lfc.active,
            lfc.evidence,
            lfc.reason,
            lfc.multiplier,
            lfc.compensation_enabled,
            lfc.driver_guarded,
        );
        let stab = &output.stability;
        let clamp = stab.clamped_interval_ns.map_or_else(String::new, |ns| {
            format!(" clamp={:.3} ms", ns as f64 / 1e6)
        });
        let _ = writeln!(
            text,
            "  stability: mode={} active={} reason={} activations={} suppress_vrr={}{clamp}",
            stab.mode, stab.active, stab.reason, stab.activations, stab.suppress_vrr,
        );
        let est = &output.estimated_cadence;
        let fresh_hz = est.fresh_scene_fps_mhz.map_or_else(
            || "-".to_owned(),
            |mhz| format!("{:.2} Hz", f64::from(mhz) / 1000.0),
        );
        let flip_hz = est.flip_fps_mhz.map_or_else(
            || "-".to_owned(),
            |mhz| format!("{:.2} Hz", f64::from(mhz) / 1000.0),
        );
        let _ = writeln!(
            text,
            "  cadence ({}): fresh_scene={fresh_hz} flip={flip_hz} (present returns and flip completions, CLOCK_MONOTONIC)",
            est.kind
        );
        let c = &output.counters;
        let _ = writeln!(
            text,
            "  counters: fresh_frames={} direct_scanout={} repeats_completed={} repeats_scheduled={} repeats_cancelled={} driver_guard_suppressions={} idle_wakeups={}",
            c.fresh_frames,
            c.direct_scanout_fresh_frames,
            c.repeat_flips_completed,
            c.repeat_flips_scheduled,
            c.repeat_flips_cancelled,
            c.driver_guard_suppressions,
            c.idle_wakeups,
        );
    }
    text
}

/// That the configuration passed its TEST, then each output it lights a line:
/// `NAME: MODE HDR|SDR FOURCC:MODIFIER` (the first buffer it would scan out).
fn tested(t: &TestedOutputs) -> String {
    let mut text = String::from("the configuration passes its TEST (nothing was applied)\n");
    for output in &t.outputs {
        let mode = &output.mode;
        let refresh = mode
            .refresh_mhz
            .map(|mhz| format!("@{}Hz", f64::from(mhz) / 1000.0))
            .unwrap_or_default();
        let _ = writeln!(
            text,
            "{}: {}x{}{refresh} {} {}:{:#018x}",
            output.name,
            mode.width,
            mode.height,
            if output.hdr { "HDR" } else { "SDR" },
            output.format,
            output.modifier
        );
    }
    text
}

/// One line per toplevel: its identifier and its app_id (`-` for none); with `focused`, the
/// identifier alone (for `grim -T "$(kokectl debug toplevels --focused)"`).
fn toplevels(t: &Toplevels, focused: bool) -> String {
    let mut text = String::new();
    for toplevel in &t.toplevels {
        if focused {
            let _ = writeln!(text, "{}", toplevel.id);
        } else {
            let app_id = if toplevel.app_id.is_empty() {
                "-"
            } else {
                &toplevel.app_id
            };
            let _ = write!(text, "{} {app_id}", toplevel.id);
            if toplevel.content_type != "none" {
                let _ = write!(text, " {}", toplevel.content_type);
            }
            text.push('\n');
        }
    }
    text
}

/// One line per kind: its name, its count and its bytes, in columns.
fn census(c: &Census) -> String {
    let width = c.kinds.iter().map(|k| k.name.len()).max().unwrap_or(0);
    let mut text = String::new();
    for kind in &c.kinds {
        let _ = writeln!(
            text,
            "{:<width$}  {:>8}  {:>12}",
            kind.name, kind.count, kind.bytes
        );
    }
    text
}

/// Per output: how many frames have GPU times, what the output was asked and what its
/// attempts ended in (if kokeWM counts them), the spread of each pass's time (p50, p99 and
/// max in ms, by nearest rank; M4's kinds of offscreen pass and the glasses' blur over the
/// frames that recorded them), and the latest frames; then the effects the GPU time budget
/// sent back.
fn frames(f: &Frames) -> String {
    const LATEST: usize = 5;
    let mut text = String::new();
    for output in &f.outputs {
        let measured: Vec<Passes> = output
            .frames
            .iter()
            .filter_map(|frame| Passes::of(&frame.gpu))
            .collect();
        let count = |state: GpuTime| output.frames.iter().filter(|f| f.gpu == state).count();
        let _ = write!(
            text,
            "{}: {} frames, GPU times of {}",
            output.name,
            output.frames.len(),
            measured.len()
        );
        for (state, name) in [
            (GpuTime::Pending, "pending"),
            (GpuTime::Unknown, "unknown"),
            (GpuTime::NoWork, "without GPU work"),
        ] {
            let n = count(state);
            if n > 0 {
                let _ = write!(text, ", {n} {name}");
            }
        }
        text.push('\n');
        if let Some(c) = &output.counts {
            counts(&mut text, c);
        }
        starts(&mut text, &output.frames);
        if !measured.is_empty() {
            text.push_str("  pass        p50 ms    p99 ms    max ms\n");
            for (i, pass) in Passes::ALWAYS.into_iter().enumerate() {
                spread(
                    &mut text,
                    pass,
                    measured.iter().map(|m| m.always[i]).collect(),
                    None,
                );
            }
            // M4's kinds of offscreen pass and the blur, over the frames that recorded them.
            for (i, pass) in Passes::OFFSCREEN.into_iter().enumerate() {
                let values: Vec<u64> = measured.iter().filter_map(|m| m.offscreen[i]).collect();
                if !values.is_empty() {
                    let n = values.len();
                    spread(&mut text, pass, values, Some(n));
                }
            }
            spread(
                &mut text,
                "total",
                measured.iter().map(Passes::total).collect(),
                None,
            );
        }
        let skip = output.frames.len().saturating_sub(LATEST);
        if output.frames.iter().any(|f| f.timing.is_some()) {
            text.push_str("  CLOCK_MONOTONIC: first applied client commit, render start, submit (present return), DRM flip event timestamp (kernel estimate)\n");
            presentation_spread(&mut text, &output.frames);
        }
        for frame in &output.frames[skip..] {
            let _ = match Passes::of(&frame.gpu) {
                Some(passes) => {
                    let [upload, scene, backdrop, encode, capture] = passes.always.map(ms);
                    let mut line = format!(
                        "  {}: upload {upload:.3} scene {scene:.3} backdrop {backdrop:.3} \
                         encode {encode:.3} capture {capture:.3}",
                        label(frame),
                    );
                    for (pass, time) in Passes::OFFSCREEN.iter().zip(passes.offscreen) {
                        if let Some(time) = time {
                            let _ = write!(line, " {pass} {:.3}", ms(time));
                        }
                    }
                    writeln!(
                        text,
                        "{line} ms (total {:.3}){}",
                        ms(passes.total()),
                        start_of(frame)
                    )
                }
                None => {
                    let state = match frame.gpu {
                        GpuTime::Pending => "pending",
                        GpuTime::NoWork => "no GPU work",
                        GpuTime::Unknown | GpuTime::Measured { .. } => "unknown",
                    };
                    writeln!(text, "  {}: {state}{}", label(frame), start_of(frame))
                }
            };
            if let Some(timing) = &frame.timing {
                frame_timing(&mut text, timing);
            }
        }
    }
    if !f.reverted.is_empty() {
        let reverted: Vec<String> = f
            .reverted
            .iter()
            .map(|r| format!("{} ({})", r.name, r.pass))
            .collect();
        let _ = writeln!(
            text,
            "effects sent back to their defaults by the GPU time budget: {}",
            reverted.join(", ")
        );
    }
    text
}

fn presentation_spread(text: &mut String, frames: &[FrameTime]) {
    let mut commit = Vec::new();
    let mut flip = Vec::new();
    let mut interval = Vec::new();
    for sample in frames.iter().filter_map(|f| f.timing) {
        commit.extend(sample.commit_to_submit_ns);
        flip.extend(sample.submit_to_flip_ns);
        interval.extend(sample.interval_ns);
    }
    if commit.is_empty() && flip.is_empty() && interval.is_empty() {
        return;
    }
    text.push_str("  measured intervals         p50 ms    p99 ms    max ms\n");
    for (label, values) in [
        ("client commit to submit", commit),
        ("submit to DRM event", flip),
        ("flip interval", interval),
    ] {
        if !values.is_empty() {
            let n = values.len();
            spread(text, &format!("{label:<23}"), values, Some(n));
        }
    }
}

fn frame_timing(text: &mut String, timing: &reply::FrameTiming) {
    use reply::FlipState;

    let state = match timing.state {
        FlipState::Pending => "pending",
        FlipState::Measured => "measured",
        FlipState::NoTimestamp => "no timestamp",
        FlipState::InvalidOrder => "invalid timestamp order",
        FlipState::Failed => "failed",
        FlipState::Reset => "reset",
        FlipState::Unknown => "unknown",
    };
    let _ = write!(text, "    flip {state}");
    if let Some(vrr) = timing.vrr {
        text.push_str(if vrr { " (VRR)" } else { " (fixed)" });
    }
    for (label, value) in [
        ("commit→submit", timing.commit_to_submit_ns),
        ("render→submit", timing.render_to_submit_ns),
        ("submit→flip", timing.submit_to_flip_ns),
        ("interval", timing.interval_ns),
    ] {
        if let Some(ns) = value {
            let _ = write!(text, ", {label} {:.3} ms", ms(ns));
        }
    }
    if let Some(ns) = timing.target_deviation_ns {
        let _ = write!(text, ", flip−estimated target {:+.3} ms", ns as f64 / 1e6);
    }
    text.push('\n');
}

/// An output's counts in one line (judgment-log 146.3): `output N: damage in D of I
/// iterations (CAUSE n, …); animation asks A, frame-callback asks F; T attempts: n submitted,
/// n skipped, n captured, n failed; W wl_outputs bound`, the zero causes, asks and outcomes
/// left out.
fn counts(text: &mut String, c: &OutputCounts) {
    let a = &c.asks;
    let _ = write!(
        text,
        "  output {}: damage in {} of {} iterations",
        c.output_id, a.damaged, c.iterations
    );
    let causes: Vec<String> = [
        ("commit", a.commit),
        ("destroyed", a.destroyed),
        ("scene", a.scene),
        ("moved", a.moved),
        ("cursor", a.cursor),
        ("scanout", a.scanout),
        ("rebuilt", a.rebuilt),
        ("debug-scene", a.debug_scene),
    ]
    .into_iter()
    .filter(|&(_, n)| n > 0)
    .map(|(cause, n)| format!("{cause} {n}"))
    .collect();
    if !causes.is_empty() {
        let _ = write!(text, " ({})", causes.join(", "));
    }
    let asks: Vec<String> = [
        ("animation asks", a.animating),
        ("frame-callback asks", a.callbacks),
    ]
    .into_iter()
    .filter(|&(_, n)| n > 0)
    .map(|(ask, n)| format!("{ask} {n}"))
    .collect();
    if !asks.is_empty() {
        let _ = write!(text, "; {}", asks.join(", "));
    }
    let t = &c.attempts;
    let outcomes = [
        (t.submitted, "submitted"),
        (t.skipped, "skipped"),
        (t.captured, "captured"),
        (t.failed, "failed"),
    ];
    let total: u128 = outcomes.iter().map(|&(n, _)| u128::from(n)).sum();
    let _ = write!(text, "; {total} attempts");
    let outcomes: Vec<String> = outcomes
        .into_iter()
        .filter(|&(n, _)| n > 0)
        .map(|(n, outcome)| format!("{n} {outcome}"))
        .collect();
    if !outcomes.is_empty() {
        let _ = write!(text, ": {}", outcomes.join(", "));
    }
    let _ = writeln!(text, "; {} wl_outputs bound", c.wl_outputs);
}

/// The starts of an output's frames summed up (m5a-plan 4.7), if any was planned: `starts:
/// N planned, M at once (REASON n, …), L late timers, E drawn early, O overloads`.
fn starts(text: &mut String, frames: &[FrameTime]) {
    let starts: Vec<&FrameStart> = frames.iter().filter_map(|f| f.start.as_ref()).collect();
    if starts.is_empty() {
        return;
    }
    let planned = starts.iter().filter(|s| s.reason == "planned").count();
    let mut reasons: Vec<(&str, usize)> = Vec::new();
    for start in starts.iter().filter(|s| s.reason != "planned") {
        match reasons.iter_mut().find(|(r, _)| *r == start.reason) {
            Some((_, n)) => *n += 1,
            None => reasons.push((&start.reason, 1)),
        }
    }
    reasons.sort_unstable();
    let at_once: usize = reasons.iter().map(|(_, n)| n).sum();
    let reasons: Vec<String> = reasons.iter().map(|(r, n)| format!("{r} {n}")).collect();
    let count = |f: fn(&FrameStart) -> bool| starts.iter().filter(|s| f(s)).count();
    let late = count(|s| s.replan.as_deref() == Some("late"));
    let early = count(|s| s.replan.as_deref().is_some_and(|r| r.starts_with("early")));
    let overloads = count(|s| s.overload);
    let reasons = if reasons.is_empty() {
        String::new()
    } else {
        format!(" ({})", reasons.join(", "))
    };
    let _ = writeln!(
        text,
        "  starts: {planned} planned, {at_once} at once{reasons}, {late} late timers, \
         {early} drawn early, {overloads} overloads"
    );
}

/// What a frame's line tells of its start, if it was planned: `; start planned +OFFSET ms
/// (…)` or `; start at once: REASON (…)`, with the estimate, the class, how its wait ended
/// and an overload.
fn start_of(frame: &FrameTime) -> String {
    let Some(start) = &frame.start else {
        return String::new();
    };
    let mut details = Vec::new();
    if let Some(estimate) = start.estimate_ns {
        details.push(format!("estimate {:.3} ms", ms(estimate)));
    }
    details.push(start.class.clone());
    match (start.replan.as_deref(), start.late_ns) {
        (Some("late"), Some(late)) => details.push(format!("timer late {:.3} ms", ms(late))),
        (Some(replan), _) => match replan.strip_prefix("early:") {
            Some(why) => details.push(format!("drawn early: {why}")),
            None => details.push(replan.to_owned()),
        },
        (None, _) => {}
    }
    if start.overload {
        details.push("overload".to_owned());
    }
    let when = match (start.reason.as_str(), start.offset_ns) {
        ("planned", Some(offset)) => format!("planned +{:.3} ms", ms(offset)),
        ("planned", None) => "planned".to_owned(),
        (reason, _) => format!("at once: {reason}"),
    };
    format!("; start {when} ({})", details.join(", "))
}

/// `debug scheduler predictive on|off`: what the predictive start is now.
fn scheduler(s: &Scheduler) -> String {
    format!(
        "predictive start {}\n",
        if s.predictive { "on" } else { "off" }
    )
}

/// How a line names its frame: by its id and its GPU point, the id alone for a frame without
/// GPU work, the point alone for captures without a frame (and a kokeWM without frame ids).
fn label(frame: &FrameTime) -> String {
    match (frame.frame, frame.point) {
        (Some(id), Some(point)) => format!("frame {id} point {point}"),
        (Some(id), None) => format!("frame {id}"),
        (None, Some(point)) => format!("point {point}"),
        (None, None) => "a frame".into(),
    }
}

/// Nanoseconds in milliseconds.
fn ms(ns: impl Into<u128>) -> f64 {
    ns.into() as f64 / 1e6
}

/// The passes of a frame with GPU times.
struct Passes {
    /// The passes every frame has, as [`Passes::ALWAYS`] names them.
    always: [u64; 5],
    /// The passes a frame may not have, as [`Passes::OFFSCREEN`] names them, if recorded:
    /// M4's kinds of offscreen pass and the glasses' blur (judgment-log 133).
    offscreen: [Option<u64>; 5],
}

impl Passes {
    const ALWAYS: [&str; 5] = ["upload", "scene", "backdrop", "encode", "capture"];
    const OFFSCREEN: [&str; 5] = ["snapshot", "layer", "mip-gen", "post", "blur"];

    /// The passes of `gpu`, if measured.
    fn of(gpu: &GpuTime) -> Option<Self> {
        match *gpu {
            GpuTime::Measured {
                upload_ns,
                scene_ns,
                backdrop_ns,
                encode_ns,
                capture_ns,
                snapshot_ns,
                layer_ns,
                mip_gen_ns,
                post_ns,
                blur_ns,
            } => Some(Self {
                always: [upload_ns, scene_ns, backdrop_ns, encode_ns, capture_ns],
                offscreen: [snapshot_ns, layer_ns, mip_gen_ns, post_ns, blur_ns],
            }),
            GpuTime::NoWork | GpuTime::Pending | GpuTime::Unknown => None,
        }
    }

    /// The passes' sum, wide enough for every pass near `u64::MAX` (G2-9).
    fn total(&self) -> u128 {
        (self.always.iter().chain(self.offscreen.iter().flatten()))
            .map(|&ns| u128::from(ns))
            .sum()
    }
}

/// A row of the spread: `pass`'s p50, p99 and max over `values` (in ns, at least one, by
/// nearest rank), with how many frames it is of when `of` gives it (the rows of the passes
/// that only some frames record, M4's offscreen kinds and the blur, give it always, every
/// frame's count among them; J-10027's i6).
fn spread<T: Copy + Ord + Into<u128>>(
    text: &mut String,
    pass: &str,
    mut values: Vec<T>,
    of: Option<usize>,
) {
    values.sort_unstable();
    let last = values.len() - 1;
    let at = |q: f64| ms(values[(last as f64 * q).round() as usize]);
    let _ = write!(
        text,
        "  {pass:<8} {:>9.3} {:>9.3} {:>9.3}",
        at(0.5),
        at(0.99),
        at(1.0)
    );
    if let Some(n) = of {
        let _ = write!(text, " ({n} frames)");
    }
    text.push('\n');
}

/// The declared overview modes (M7's O1, O3): where they come from, then one line per mode or
/// refused id, with the output it is open on; nothing from a kokeWM before them.
fn overview_modes(text: &mut String, e: &Effects) {
    let source = match e.overview_source.as_str() {
        "declared" => "declared (the policy's)",
        "default" => "default (kokeWM's copy of the policy's default tier)",
        "none" => "none (no declared mode and no copy)",
        "emergency" => "emergency (no declared mode and no copy: no overview mode opens)",
        other => other,
    };
    if source.is_empty() {
        return;
    }
    let none = if e.overview_source == "declared" && e.overviews.is_empty() {
        ": none declared"
    } else {
        ""
    };
    let _ = writeln!(text, "overview modes from: {source}{none}");
    for m in &e.overviews {
        let Some(revision) = m.revision else {
            let why = m.refused.as_deref().unwrap_or("-");
            let _ = writeln!(text, "  overview mode {}: refused ({why})", m.id);
            continue;
        };
        let package = if m.default_package { " (default)" } else { "" };
        let draws = if m.draw_paths.is_empty() {
            "in place".to_owned()
        } else {
            m.draw_paths.join(" and ")
        };
        let _ = write!(
            text,
            "  overview mode {} r{revision}{package}: {}, draws {draws}",
            m.id, m.source
        );
        if let Some(open) = &m.open {
            let _ = write!(text, ", open on {} ({})", open.output, open.phase);
        }
        if let Some(why) = &m.stopped {
            let _ = write!(text, ", stopped ({why})");
        }
        if let Some(why) = &m.refused {
            let _ = write!(text, ", its last declaration refused ({why})");
        }
        text.push('\n');
    }
    if e.overviews.iter().any(|m| m.stopped.is_some()) {
        text.push_str(
            "  a stopped overview mode comes back with `kokectl effects reset` (no name) or a \
             config reload\n",
        );
    }
    if e.overview_sends > 0 || e.overview_sends_not_sent > 0 {
        let _ = writeln!(
            text,
            "  overview sends: {} (each moved a window and its family into another workspace or \
             within its own; {} not sent: the window went or left the output, or the workspace \
             left the grid)",
            e.overview_sends, e.overview_sends_not_sent
        );
    }
}

/// The users' shaders (G5, m7-plan 4.7): one line each, by its key, with its state, its trial
/// and the user watch's revert; nothing for a session without them. Without the trial markers
/// none draws (AU-4): an untried one's trial says so.
fn user_shaders(text: &mut String, e: &Effects) {
    if e.shaders.is_empty() {
        return;
    }
    text.push_str("user shaders (by the SHA-256 of their declared words):\n");
    for shader in &e.shaders {
        let mut state = match &shader.reason {
            Some(reason) => format!("{} ({reason})", shader.state),
            None => shader.state.clone(),
        };
        if let Some(pipeline) = &shader.pipeline {
            let _ = write!(state, ", pipeline {pipeline}");
        }
        let back = shader
            .reverted
            .as_ref()
            .map_or_else(String::new, |pass| format!(", sent back ({pass})"));
        let trial = if e.markers == "off" && shader.trial == "untried" {
            "off (not drawn)"
        } else {
            shader.trial.as_str()
        };
        let _ = writeln!(text, "  {} {state}, trial {trial}{back}", shader.key);
    }
    let resettable = e
        .shaders
        .iter()
        .any(|s| s.trial == "quarantined" || s.state == "quarantined" || s.reverted.is_some());
    if resettable {
        text.push_str(
            "  a quarantined or sent back shader is tried again after `kokectl effects reset` \
             (no name)\n",
        );
    }
}

/// The heavy effects: how their trial markers are kept, one line per effect, and the
/// budget's windows.
fn effects(e: &Effects) -> String {
    let mut text = match e.markers.as_str() {
        "on" => format!("trial markers: on (build {})\n", e.build),
        "off" => format!(
            "trial markers: off, no heavy effect or user shader runs: {}\n",
            e.markers_off
        ),
        "bypassed" => "trial markers: bypassed (--debug-no-trial-markers)\n".to_owned(),
        other => format!("trial markers: {other}\n"),
    };
    let source = match e.source.as_str() {
        "declared" => "declared (the policy's)",
        "default" => "default (kokeWM's copy of the policy's default tier)",
        "emergency" => "emergency (no declared effect and no copy: transitions at once)",
        other => other,
    };
    if !source.is_empty() {
        let _ = writeln!(text, "effects from: {source}");
    }
    match &e.copy {
        Some(copy) if copy.disabled => {
            text.push_str("declared copy: off (no writable state directory)\n");
        }
        Some(copy) => {
            let _ = writeln!(
                text,
                "declared copy: {} bytes, {} writes, {} unusable, {} too large, {} failed",
                copy.bytes, copy.writes, copy.unusable, copy.too_large, copy.failed
            );
        }
        None => {}
    }
    let simulations = match e.simulation_source.as_str() {
        "declared" => "declared (the policy's)",
        "default" => "default (kokeWM's copy of the policy's default tier)",
        "none" => "none (no declared simulation and no copy: windows move without wobbling)",
        other => other,
    };
    if !simulations.is_empty() {
        let none = if e.simulation_source == "declared" && e.simulations.is_empty() {
            ": none declared"
        } else {
            ""
        };
        let _ = writeln!(text, "simulations from: {simulations}{none}");
    }
    for s in &e.simulations {
        let package = if s.default_package { " (default)" } else { "" };
        let state = match (&s.stopped, &s.off_by_config) {
            (Some(why), _) => format!("stopped ({why})"),
            (None, Some(path)) => format!("off ({path} = false)"),
            (None, None) => "runs".to_owned(),
        };
        let _ = writeln!(
            text,
            "  simulation {} r{}{package}: {state}",
            s.id, s.revision
        );
    }
    if e.simulations.iter().any(|s| s.stopped.is_some()) {
        text.push_str(
            "  a stopped simulation comes back with `kokectl effects reset` (no name) or a \
             config reload\n",
        );
    }
    if e.forced_rests > 0 {
        let _ = writeln!(
            text,
            "  forced to rest by the catch-up cap: {} windows",
            e.forced_rests
        );
    }
    overview_modes(&mut text, e);
    text.push_str("effect        trial        budget\n");
    for effect in &e.effects {
        let budget = effect
            .reverted
            .as_ref()
            .map_or_else(|| "-".to_owned(), |pass| format!("sent back ({pass})"));
        let _ = writeln!(text, "{:<13} {:<12} {budget}", effect.name, effect.trial);
    }
    user_shaders(&mut text, e);
    let (cpu, gpu): (Vec<_>, Vec<_>) = e.windows.iter().partition(|w| w.pass == "cpu");
    if !gpu.is_empty() {
        text.push_str("budget windows (the latest 2 s; an overrun is twice the budget):\n");
        for w in gpu {
            let output = if w.output.is_empty() {
                "device"
            } else {
                &w.output
            };
            let _ = writeln!(
                text,
                "  {:<9} {output:<8} budget {:.3} ms: {} submissions, {} over",
                w.pass,
                ms(w.budget_ns),
                w.submissions,
                w.over
            );
        }
    }
    if !cpu.is_empty() {
        text.push_str(
            "budget windows of the CPU watch (the latest 2 s; the budget is the kind's share of \
             a frame on the main thread):\n",
        );
        for w in cpu {
            let _ = writeln!(
                text,
                "  {:<12} budget {:.3} ms: {} frames, {} over",
                w.declaration,
                ms(w.budget_ns),
                w.submissions,
                w.over
            );
        }
    }
    if !e.stopped.is_empty() {
        text.push_str(
            "stopped by the CPU watch for the session (a reload, `effects reset` or a new \
             revision brings it back):\n",
        );
        for s in &e.stopped {
            let standing = s
                .stands_for
                .as_ref()
                .map_or_else(String::new, |built_in| format!(" (default {built_in})"));
            let _ = writeln!(
                text,
                "  {} {} r{}{standing}: {}, median {:.3} ms, longest {:.3} ms",
                s.kind,
                s.id,
                s.revision,
                s.reason,
                ms(s.median_ns),
                ms(s.longest_ns)
            );
        }
    }
    if !e.blur.is_empty() {
        text.push_str("blur (each output's glasses):\n");
        for b in &e.blur {
            let state = match (b.state.as_str(), &b.reason, b.cooling_left_ms) {
                ("fallback", reason, left) => format!(
                    "fallback ({}) for {} s more, then a probe",
                    reason.as_deref().unwrap_or("?"),
                    seconds(left.unwrap_or(0))
                ),
                ("probe", ..) => "probe (measured again)".to_owned(),
                (state, ..) => state.to_owned(),
            };
            // Judgment-log 136 (J-10237): the glasses that blur where an effect draws their
            // windows, once any did; then, judgment-log 131, 134 (J-10058), the glasses past the
            // output's blur area, those that keep their blur now, and those that draw their
            // tint alone, once any did.
            let mut counts = String::new();
            if b.mapped > 0 || b.mapped_total > 0 {
                let _ = write!(
                    counts,
                    "; {} glasses blur under an effect now, {} in the session",
                    b.mapped, b.mapped_total
                );
            }
            if b.past_area_kept > 0 {
                let _ = write!(
                    counts,
                    "; {} glasses past the blur area keep their blur",
                    b.past_area_kept
                );
            }
            if b.past_area > 0 || b.past_area_total > 0 {
                let whose = if b.past_area_kept == 0 {
                    " glasses past the blur area"
                } else {
                    ""
                };
                let _ = write!(
                    counts,
                    "; {}{whose} draw their tint alone now, {} in the session",
                    b.past_area, b.past_area_total
                );
            }
            let _ = writeln!(
                text,
                "  {:<8} {state}; next cooling {} s; {} blurs in {} batches, {} reuses{counts}",
                b.output,
                seconds(b.next_cooling_ms),
                b.blurs,
                b.batches,
                b.reuses
            );
        }
    }
    text
}

/// `ms` milliseconds in seconds, as short as exact (`7.25`, `20`).
fn seconds(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

/// One line per capture session: its number, what it captures, its sink, its client, how
/// it shows the cursor, its size and path (`-` before a frame), its interval (`asked` when
/// its client asks for each frame) and its counts; then the bytes the captures hold.
fn captures(c: &Captures) -> String {
    let mut text = String::new();
    if c.sessions.is_empty() {
        text.push_str("no capture sessions\n");
    }
    for s in &c.sessions {
        let pid = s.pid.map_or_else(|| "-".to_owned(), |pid| pid.to_string());
        let exe = if s.exe.is_empty() { "-" } else { &s.exe };
        let path = if s.path.is_empty() { "-" } else { &s.path };
        let interval = s.interval_ns.map_or_else(
            || "asked".to_owned(),
            |ns| format!("every {:.3} ms", ns as f64 / 1e6),
        );
        let _ = writeln!(
            text,
            "{}: {} {} {} pid {pid} {exe} cursor {} {}x{} {path} {interval} frames {} missed {} \
             late {} hdr_clipped {} hdr_tonemapped_frames {}",
            s.id,
            s.source,
            s.target,
            s.sink,
            s.cursor,
            s.width,
            s.height,
            s.frames,
            s.missed,
            s.late,
            s.hdr_clipped,
            s.hdr_tonemapped_frames
        );
    }
    let _ = writeln!(text, "buffers {} bytes", c.buffer_bytes);
    text
}

#[cfg(test)]
mod tests {
    use koke_ipc::reply::{Census, CensusKind, Mirror, Mode, Output, Outputs, Version};
    use koke_ipc::{IpcError, PROTOCOL_VERSION, Request, Response, Value};

    use super::reply;

    /// The payload of `response`, a success as kokeWM sends it.
    fn value(response: Response) -> Value {
        match response {
            Response::Ok(value) => value,
            error => panic!("{error:?}"),
        }
    }

    #[test]
    fn version_shows_both_versions_and_the_protocol() {
        let payload = value(Response::ok(&Version {
            compositor: "9.8.7".into(),
            protocol: PROTOCOL_VERSION,
        }));
        let text = reply(&Request::Version, payload).unwrap();
        assert_eq!(
            text,
            format!(
                "kokewm 9.8.7 (protocol {PROTOCOL_VERSION})\nkokectl {} (protocol {PROTOCOL_VERSION})\n",
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    /// m5a-plan X2: a configuration that passes its TEST, then each output it lights a line.
    #[test]
    fn a_tested_configuration_names_each_output_it_lights() {
        use koke_ipc::reply::{TestedOutput, TestedOutputs};
        let tested = |name: &str, refresh_mhz, hdr, format: &str, modifier| TestedOutput {
            name: name.into(),
            mode: Mode {
                width: 3840,
                height: 2160,
                refresh_mhz: Some(refresh_mhz),
            },
            hdr,
            format: format.into(),
            modifier,
        };
        let payload = value(Response::ok(&TestedOutputs {
            outputs: vec![
                tested("DP-2", 143_998, true, "XR30", 0x0100_0000_0000_0009),
                tested("DP-4", 60_000, false, "XR24", 0),
            ],
        }));

        let text = reply(&Request::OutputTest { changes: vec![] }, payload).unwrap();

        assert_eq!(
            text,
            "the configuration passes its TEST (nothing was applied)\n\
             DP-2: 3840x2160@143.998Hz HDR XR30:0x0100000000000009\n\
             DP-4: 3840x2160@60Hz SDR XR24:0x0000000000000000\n"
        );
    }

    #[test]
    fn outputs_are_one_line_each() {
        let output = |name: &str, scale, x, refresh_mhz, sdr_white: Option<f64>| Output {
            name: name.into(),
            make: "Maker".into(),
            model: "27M2V".into(),
            serial: String::new(),
            mode: Mode {
                width: 3840,
                height: 2160,
                refresh_mhz,
            },
            scale,
            transform: "normal".into(),
            x,
            y: 0,
            width: 2560,
            height: 1440,
            hdr: sdr_white.is_some(),
            sdr_white,
            is_virtual: false,
        };
        let payload = value(Response::ok(&Outputs {
            outputs: vec![
                output("DP-2", 1.5, 1920, Some(143_998), Some(203.0)),
                output("DP-4", 1.0, 4480, None, None),
            ],
            mirrors: vec![],
        }));
        let text = reply(&Request::Outputs, payload).unwrap();
        assert_eq!(
            text,
            "DP-2: 3840x2160@143.998Hz scale 1.5 normal at 1920,0 (2560x1440) HDR (SDR white 203) Maker 27M2V\n\
             DP-4: 3840x2160 scale 1 normal at 4480,0 (2560x1440) SDR Maker 27M2V\n"
        );
    }

    #[test]
    fn the_outputs_that_mirror_follow_the_others() {
        let mirror = |name: &str, model: &str, hdr, source: Option<&str>| Mirror {
            name: name.into(),
            make: "Maker".into(),
            model: model.into(),
            serial: String::new(),
            mode: Mode {
                width: 1920,
                height: 1080,
                refresh_mhz: Some(59_940),
            },
            transform: "normal".into(),
            hdr,
            source: source.map(Into::into),
        };
        let shown = Output {
            name: "DP-2".into(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            mode: Mode {
                width: 3840,
                height: 2160,
                refresh_mhz: None,
            },
            scale: 1.0,
            transform: "normal".into(),
            x: 0,
            y: 0,
            width: 3840,
            height: 2160,
            hdr: false,
            sdr_white: None,
            is_virtual: false,
        };
        let payload = value(Response::ok(&Outputs {
            outputs: vec![shown],
            mirrors: vec![
                mirror("HDMI-A-1", "Projector", false, Some("DP-2")),
                mirror("DP-4", "", true, None),
            ],
        }));
        let text = reply(&Request::Outputs, payload).unwrap();
        assert_eq!(
            text,
            "DP-2: 3840x2160 scale 1 normal at 0,0 (3840x2160) SDR\n\
             HDMI-A-1: 1920x1080@59.94Hz normal mirrors DP-2 SDR Maker Projector\n\
             DP-4: 1920x1080@59.94Hz normal black (its source is away) HDR Maker\n"
        );
    }

    /// m5a-plan 4.6: `output status` names each output, then says its VRR (the lines
    /// m5a-s9's report reads: `vrr: on-demand …` under `DP-2:`).
    #[test]
    fn the_output_status_says_each_outputs_vrr() {
        use koke_ipc::reply::{OutputStatus, OutputStatuses, VrrStatus};

        let status = |name: &str, vrr| OutputStatus {
            name: name.into(),
            vrr,
        };
        let capable = VrrStatus {
            mode: "on-demand".into(),
            unsupported: None,
            range: Some("48-160 Hz from edid-1.4".into()),
            wanted: true,
            applied: Some(true),
            engaged: Some("fullscreen".into()),
            needs_modeset: false,
        };
        let payload = value(Response::ok(&OutputStatuses {
            outputs: vec![
                status("DP-2", capable.clone()),
                status(
                    "DP-1",
                    VrrStatus {
                        mode: "on-demand".into(),
                        wanted: true,
                        applied: None,
                        engaged: Some("always".into()),
                        needs_modeset: true,
                        ..capable.clone()
                    },
                ),
                status(
                    "DP-3",
                    VrrStatus {
                        mode: "off".into(),
                        wanted: false,
                        applied: Some(false),
                        engaged: None,
                        ..capable
                    },
                ),
                status(
                    "HDMI-A-2",
                    VrrStatus {
                        mode: "on-demand".into(),
                        unsupported: Some("not vrr_capable".into()),
                        range: None,
                        wanted: false,
                        applied: None,
                        engaged: None,
                        needs_modeset: false,
                    },
                ),
            ],
            unchecked_client_formats: Vec::new(),
        }));
        let text = reply(&Request::OutputStatus, payload).unwrap();
        assert_eq!(
            text,
            "DP-2:\n  vrr: on-demand (applied: on, wanted: on, engaged: fullscreen) \
             (range 48-160 Hz from edid-1.4)\n\
             DP-1:\n  vrr: on-demand (applied: unknown, wanted: on, engaged: always) \
             (range 48-160 Hz from edid-1.4) (cannot toggle without modeset: always)\n\
             DP-3:\n  vrr: off (applied: off, wanted: off) (range 48-160 Hz from edid-1.4)\n\
             HDMI-A-2:\n  vrr: unsupported (not vrr_capable)\n"
        );
    }

    /// J-2859: after the outputs, `output status` lists the client formats whose start-up
    /// check did not finish, each `FOURCC:MODIFIER unchecked (timeout)`; nothing when every
    /// check finished.
    #[test]
    fn the_output_status_lists_the_unchecked_client_formats() {
        use koke_ipc::reply::{ClientFormatPair, OutputStatuses};

        let pair = |format: &str, modifier| ClientFormatPair {
            format: format.into(),
            modifier,
        };
        let payload = value(Response::ok(&OutputStatuses {
            outputs: Vec::new(),
            unchecked_client_formats: vec![pair("XR30", 0), pair("NV12", 0x0100_0000_0000_0009)],
        }));
        let text = reply(&Request::OutputStatus, payload).unwrap();
        assert_eq!(
            text,
            "client formats:\n  XR30:0x0000000000000000 unchecked (timeout)\n  \
             NV12:0x0100000000000009 unchecked (timeout)\n"
        );
        let none = value(Response::ok(&OutputStatuses {
            outputs: Vec::new(),
            unchecked_client_formats: Vec::new(),
        }));
        assert_eq!(reply(&Request::OutputStatus, none).unwrap(), "");
    }

    /// m5b-plan Q4 (s10-check): `output NAME color` tells the transfer function, the
    /// primaries, the luminances and the target the output is advertised with, a line each.
    #[test]
    fn the_output_color_tells_the_advertised_description() {
        use koke_ipc::reply::{Chromaticities, OutputColor, SignalLuminance, TargetLuminance};

        let bt2020 = Chromaticities {
            red: [0.708, 0.292],
            green: [0.17, 0.797],
            blue: [0.131, 0.046],
            white: [0.3127, 0.329],
        };
        let panel = Chromaticities {
            red: [0.6787, 0.3125],
            green: [0.2754, 0.6445],
            blue: [0.1494, 0.0605],
            white: [0.3125, 0.3291],
        };
        let payload = value(Response::ok(&OutputColor {
            name: "DP-2".into(),
            tf: "st2084_pq".into(),
            primaries_named: Some("bt2020".into()),
            primaries: bt2020,
            luminance: SignalLuminance {
                min: 0.0,
                max: 10_000.0,
                reference: 203.0,
            },
            target_primaries: panel,
            target_luminance: TargetLuminance {
                min: 0.1064,
                max: 1107.1,
            },
            target_max_cll: Some(1107.1),
            target_max_fall: Some(972.2),
        }));
        let request = Request::OutputColor {
            output: "DP-2".into(),
        };

        let text = reply(&request, payload).unwrap();

        assert_eq!(
            text,
            "DP-2: st2084_pq, primaries bt2020 (R 0.708,0.292 G 0.17,0.797 B 0.131,0.046 \
             W 0.3127,0.329)\n  \
             luminance 0-10000 cd/m2, reference white 203 cd/m2\n  \
             target: primaries R 0.6787,0.3125 G 0.2754,0.6445 B 0.1494,0.0605 \
             W 0.3125,0.3291, luminance 0.1064-1107.1 cd/m2, max_cll 1107.1, max_fall 972.2\n"
        );
    }

    #[test]
    fn the_census_is_a_table() {
        let payload = value(Response::ok(&Census {
            kinds: vec![
                CensusKind {
                    name: "clients".into(),
                    count: 2,
                    bytes: 0,
                },
                CensusKind {
                    name: "gpu.image.shm".into(),
                    count: 12,
                    bytes: 4_194_304,
                },
            ],
        }));
        let text = reply(&Request::DebugCensus, payload).unwrap();
        assert_eq!(
            text,
            "clients               2             0\n\
             gpu.image.shm        12       4194304\n"
        );
    }

    /// Z3: `debug frames` sums each output's frames up: the spread of each pass over the
    /// frames with GPU times, the frames without, and the latest five, each by its id and its
    /// point (m5a-plan 3 の 25): a frame without GPU work by its id alone, captures without a
    /// frame by their point alone.
    #[test]
    fn frames_are_a_spread_per_pass_and_the_latest_frames() {
        use koke_ipc::reply::{FrameTime, Frames, GpuTime, OutputFrames};

        let measured = |scene_us: u64| GpuTime::Measured {
            upload_ns: 10_000,
            scene_ns: scene_us * 1000,
            backdrop_ns: 0,
            encode_ns: 120_000,
            capture_ns: 30_000,
            snapshot_ns: None,
            layer_ns: None,
            mip_gen_ns: None,
            post_ns: None,
            blur_ns: None,
        };
        let frame = |id, point, gpu| FrameTime {
            frame: Some(id),
            point: Some(point),
            t_render_ns: 0,
            timing: None,
            gpu,
            start: None,
        };
        let payload = value(Response::ok(&Frames {
            outputs: vec![
                OutputFrames {
                    name: "DP-2".into(),
                    counts: None,
                    frames: vec![
                        frame(1, 10, measured(200)),
                        frame(2, 11, measured(400)),
                        frame(3, 12, GpuTime::Unknown),
                        frame(4, 13, measured(300)),
                        FrameTime {
                            frame: Some(5),
                            point: None,
                            t_render_ns: 0,
                            timing: None,
                            gpu: GpuTime::NoWork,
                            start: None,
                        },
                        frame(6, 14, measured(250)),
                        FrameTime {
                            frame: None,
                            ..frame(0, 15, GpuTime::Pending)
                        },
                    ],
                },
                OutputFrames {
                    name: "DP-4".into(),
                    counts: None,
                    frames: vec![frame(1, 20, GpuTime::Unknown)],
                },
            ],
            reverted: vec![],
        }));
        let text = reply(&Request::DebugFrames, payload).unwrap();
        assert_eq!(
            text,
            "DP-2: 7 frames, GPU times of 4, 1 pending, 1 unknown, 1 without GPU work\n\
             \x20 pass        p50 ms    p99 ms    max ms\n\
             \x20 upload       0.010     0.010     0.010\n\
             \x20 scene        0.300     0.400     0.400\n\
             \x20 backdrop     0.000     0.000     0.000\n\
             \x20 encode       0.120     0.120     0.120\n\
             \x20 capture      0.030     0.030     0.030\n\
             \x20 total        0.460     0.560     0.560\n\
             \x20 frame 3 point 12: unknown\n\
             \x20 frame 4 point 13: upload 0.010 scene 0.300 backdrop 0.000 encode 0.120 \
             capture 0.030 ms (total 0.460)\n\
             \x20 frame 5: no GPU work\n\
             \x20 frame 6 point 14: upload 0.010 scene 0.250 backdrop 0.000 encode 0.120 \
             capture 0.030 ms (total 0.410)\n\
             \x20 point 15: pending\n\
             DP-4: 1 frames, GPU times of 0, 1 unknown\n\
             \x20 frame 1 point 20: unknown\n"
        );
    }

    /// G2-9: passes whose times sum past `u64::MAX` (a driver's timestamps out of order make
    /// one near it: `TimestampClock::between` saturates) still print their total, in the
    /// spread's row and the frame's line, never an overflow.
    #[test]
    fn frames_whose_passes_sum_past_u64_print_their_total() {
        use koke_ipc::reply::{FrameTime, Frames, GpuTime, OutputFrames};

        let payload = value(Response::ok(&Frames {
            outputs: vec![OutputFrames {
                name: "DP-2".into(),
                counts: None,
                frames: vec![FrameTime {
                    frame: Some(1),
                    point: Some(10),
                    t_render_ns: 0,
                    timing: None,
                    gpu: GpuTime::Measured {
                        upload_ns: 0,
                        scene_ns: u64::MAX,
                        backdrop_ns: 0,
                        encode_ns: u64::MAX,
                        capture_ns: 0,
                        snapshot_ns: None,
                        layer_ns: None,
                        mip_gen_ns: None,
                        post_ns: None,
                        blur_ns: None,
                    },
                    start: None,
                }],
            }],
            reverted: vec![],
        }));
        let text = reply(&Request::DebugFrames, payload).unwrap();
        let total = 2.0 * u64::MAX as f64 / 1e6;
        let near = |shown: &str| {
            let ms: f64 = shown.parse().expect("a time in ms");
            (ms - total).abs() <= total * 1e-12
        };
        let row = (text.lines())
            .find(|line| line.starts_with("  total "))
            .unwrap_or_else(|| panic!("a total row: {text}"));
        let spread: Vec<&str> = row.split_whitespace().skip(1).collect();
        assert!(
            spread.len() == 3 && spread.iter().all(|ms| near(ms)),
            "{row}"
        );
        let line = (text.lines())
            .find(|line| line.starts_with("  frame 1 point 10:"))
            .unwrap_or_else(|| panic!("the frame's line: {text}"));
        let frame = (line.split("(total ").nth(1))
            .and_then(|rest| rest.strip_suffix(')'))
            .unwrap_or_else(|| panic!("the frame's total: {line}"));
        assert!(near(frame), "{line}");
    }

    /// Judgment-log 146.3: an output with counts tells them in one line under its header:
    /// the damaged iterations of all with their causes, the animation and frame-callback asks,
    /// the attempts by outcome and the `wl_output`s bound; zero causes, asks and outcomes are
    /// left out, zero attempts are written. An output without counts has no such line.
    #[test]
    fn frames_tell_each_outputs_counts() {
        use koke_ipc::reply::{Asks, Attempts, Frames, OutputCounts, OutputFrames};

        let payload = value(Response::ok(&Frames {
            outputs: vec![
                OutputFrames {
                    name: "DP-2".into(),
                    frames: vec![],
                    counts: Some(OutputCounts {
                        output_id: 3,
                        iterations: 5021,
                        asks: Asks {
                            damaged: 812,
                            commit: 640,
                            destroyed: 1,
                            scene: 12,
                            cursor: 150,
                            debug_scene: 2,
                            animating: 7,
                            callbacks: 30,
                            ..Asks::default()
                        },
                        attempts: Attempts {
                            submitted: 70,
                            skipped: 826,
                            failed: 4,
                            ..Attempts::default()
                        },
                        wl_outputs: 17,
                    }),
                },
                OutputFrames {
                    name: "DP-4".into(),
                    frames: vec![],
                    counts: None,
                },
                OutputFrames {
                    name: "HEADLESS-1".into(),
                    frames: vec![],
                    counts: Some(OutputCounts {
                        output_id: 5,
                        iterations: 9,
                        asks: Asks {
                            callbacks: 2,
                            ..Asks::default()
                        },
                        attempts: Attempts::default(),
                        wl_outputs: 0,
                    }),
                },
            ],
            reverted: vec![],
        }));
        let text = reply(&Request::DebugFrames, payload).unwrap();
        assert_eq!(
            text,
            "DP-2: 0 frames, GPU times of 0\n\
             \x20 output 3: damage in 812 of 5021 iterations (commit 640, destroyed 1, scene 12, \
             cursor 150, debug-scene 2); animation asks 7, frame-callback asks 30; 900 attempts: \
             70 submitted, 826 skipped, 4 failed; 17 wl_outputs bound\n\
             DP-4: 0 frames, GPU times of 0\n\
             HEADLESS-1: 0 frames, GPU times of 0\n\
             \x20 output 5: damage in 0 of 9 iterations; frame-callback asks 2; 0 attempts; \
             0 wl_outputs bound\n"
        );
    }

    /// Judgment-log 146.4 (CC-06b): the attempts are summed past the widest count an answer
    /// holds, without overflow.
    #[test]
    fn frames_sum_the_attempts_past_the_widest_count() {
        use koke_ipc::reply::{Asks, Attempts, Frames, OutputCounts, OutputFrames};

        let payload = value(Response::ok(&Frames {
            outputs: vec![OutputFrames {
                name: "DP-2".into(),
                frames: vec![],
                counts: Some(OutputCounts {
                    output_id: 1,
                    iterations: 0,
                    asks: Asks::default(),
                    attempts: Attempts {
                        submitted: u64::MAX,
                        skipped: 1,
                        ..Attempts::default()
                    },
                    wl_outputs: 0,
                }),
            }],
            reverted: vec![],
        }));
        let text = reply(&Request::DebugFrames, payload).unwrap();
        assert!(
            text.contains(
                "; 18446744073709551616 attempts: 18446744073709551615 submitted, 1 skipped;"
            ),
            "{text}"
        );
    }

    /// m5a-plan T2 (4.7's visibility): the starts of an output's frames are summed up (how
    /// many started as planned, at once and why, the late timers, the frames drawn early,
    /// the overloads), and each of the latest frames tells its own start.
    #[test]
    fn frames_tell_their_starts() {
        use koke_ipc::reply::{FrameStart, FrameTime, Frames, GpuTime, OutputFrames};

        let start = |reason: &str, offset: Option<u64>, estimate: Option<u64>| FrameStart {
            target_ns: 0,
            class: "composite".into(),
            estimate_ns: estimate,
            reason: reason.into(),
            offset_ns: offset,
            overload: false,
            replan: None,
            late_ns: None,
        };
        let frame = |id, start| FrameTime {
            frame: Some(id),
            point: None,
            t_render_ns: 0,
            timing: None,
            gpu: GpuTime::NoWork,
            start,
        };
        let payload = value(Response::ok(&Frames {
            outputs: vec![OutputFrames {
                name: "DP-2".into(),
                counts: None,
                frames: vec![
                    frame(1, None),
                    frame(
                        2,
                        Some(FrameStart {
                            class: "cursor-only".into(),
                            ..start("cold", None, None)
                        }),
                    ),
                    frame(
                        3,
                        Some(FrameStart {
                            replan: Some("late".into()),
                            late_ns: Some(800_000),
                            ..start("planned", Some(1_500_000), Some(3_000_000))
                        }),
                    ),
                    frame(
                        4,
                        Some(FrameStart {
                            replan: Some("early:effect-started".into()),
                            ..start("planned", Some(1_000_000), Some(3_000_000))
                        }),
                    ),
                    frame(
                        5,
                        Some(FrameStart {
                            overload: true,
                            ..start("no-headroom", None, Some(300_000_000))
                        }),
                    ),
                ],
            }],
            reverted: vec![],
        }));
        let text = reply(&Request::DebugFrames, payload).unwrap();
        assert_eq!(
            text,
            "DP-2: 5 frames, GPU times of 0, 5 without GPU work\n\
             \x20 starts: 2 planned, 2 at once (cold 1, no-headroom 1), 1 late timers, \
             1 drawn early, 1 overloads\n\
             \x20 frame 1: no GPU work\n\
             \x20 frame 2: no GPU work; start at once: cold (cursor-only)\n\
             \x20 frame 3: no GPU work; start planned +1.500 ms (estimate 3.000 ms, \
             composite, timer late 0.800 ms)\n\
             \x20 frame 4: no GPU work; start planned +1.000 ms (estimate 3.000 ms, \
             composite, drawn early: effect-started)\n\
             \x20 frame 5: no GPU work; start at once: no-headroom (estimate 300.000 ms, \
             composite, overload)\n"
        );
    }

    /// `debug scheduler predictive on|off` tells what the predictive start is now.
    #[test]
    fn the_scheduler_switch_tells_what_it_is() {
        use koke_ipc::reply::Scheduler;

        for (predictive, line) in [
            (true, "predictive start on\n"),
            (false, "predictive start off\n"),
        ] {
            let payload = value(Response::ok(&Scheduler { predictive }));
            let text = reply(
                &Request::DebugSchedulerPredictive { on: predictive },
                payload,
            )
            .unwrap();
            assert_eq!(text, line);
        }
    }

    /// M4's kinds of offscreen pass show where a frame recorded them: a row of the spread
    /// over the frames that did, a column of the frame's line, in the total; and the
    /// effects the budget sent back show last.
    #[test]
    fn frames_show_the_offscreen_passes_they_recorded_and_the_reverted_effects() {
        use koke_ipc::reply::{FrameTime, Frames, GpuTime, OutputFrames, RevertedEffect};

        let measured = |layer_us: Option<u64>| GpuTime::Measured {
            upload_ns: 10_000,
            scene_ns: 200_000,
            backdrop_ns: 0,
            encode_ns: 100_000,
            capture_ns: 0,
            snapshot_ns: None,
            layer_ns: layer_us.map(|us| us * 1000),
            mip_gen_ns: None,
            post_ns: None,
            blur_ns: None,
        };
        let frame = |point, gpu| FrameTime {
            frame: None,
            point: Some(point),
            t_render_ns: 0,
            timing: None,
            gpu,
            start: None,
        };
        let payload = value(Response::ok(&Frames {
            outputs: vec![OutputFrames {
                name: "DP-2".into(),
                counts: None,
                frames: vec![frame(1, measured(Some(500))), frame(2, measured(None))],
            }],
            reverted: vec![RevertedEffect {
                name: "expo".into(),
                pass: "layer".into(),
            }],
        }));
        let text = reply(&Request::DebugFrames, payload).unwrap();
        assert_eq!(
            text,
            "DP-2: 2 frames, GPU times of 2\n\
             \x20 pass        p50 ms    p99 ms    max ms\n\
             \x20 upload       0.010     0.010     0.010\n\
             \x20 scene        0.200     0.200     0.200\n\
             \x20 backdrop     0.000     0.000     0.000\n\
             \x20 encode       0.100     0.100     0.100\n\
             \x20 capture      0.000     0.000     0.000\n\
             \x20 layer        0.500     0.500     0.500 (1 frames)\n\
             \x20 total        0.810     0.810     0.810\n\
             \x20 point 1: upload 0.010 scene 0.200 backdrop 0.000 encode 0.100 \
             capture 0.000 layer 0.500 ms (total 0.810)\n\
             \x20 point 2: upload 0.010 scene 0.200 backdrop 0.000 encode 0.100 \
             capture 0.000 ms (total 0.310)\n\
             effects sent back to their defaults by the GPU time budget: expo (layer)\n"
        );
    }

    /// Judgment-log 133: the glasses' blur passes show where a frame ran them, as M4's kinds
    /// of offscreen pass do: a row of the spread over the frames that blurred (with how many
    /// did), a column of the frame's line, and in the total. A frame that drew only the blurs
    /// its glasses kept has none.
    #[test]
    fn frames_show_the_blur_passes_they_ran() {
        use koke_ipc::reply::{FrameTime, Frames, GpuTime, OutputFrames};

        let measured = |blur_us: Option<u64>| GpuTime::Measured {
            upload_ns: 10_000,
            scene_ns: 200_000,
            backdrop_ns: 0,
            encode_ns: 100_000,
            capture_ns: 0,
            snapshot_ns: None,
            layer_ns: None,
            mip_gen_ns: None,
            post_ns: None,
            blur_ns: blur_us.map(|us| us * 1000),
        };
        let frame = |point, gpu| FrameTime {
            frame: None,
            point: Some(point),
            t_render_ns: 0,
            timing: None,
            gpu,
            start: None,
        };
        let payload = value(Response::ok(&Frames {
            outputs: vec![OutputFrames {
                name: "DP-2".into(),
                counts: None,
                frames: vec![
                    frame(1, measured(Some(700))),
                    frame(2, measured(None)),
                    frame(3, measured(Some(900))),
                    frame(4, measured(Some(800))),
                ],
            }],
            reverted: vec![],
        }));
        let text = reply(&Request::DebugFrames, payload).unwrap();
        assert_eq!(
            text,
            "DP-2: 4 frames, GPU times of 4\n\
             \x20 pass        p50 ms    p99 ms    max ms\n\
             \x20 upload       0.010     0.010     0.010\n\
             \x20 scene        0.200     0.200     0.200\n\
             \x20 backdrop     0.000     0.000     0.000\n\
             \x20 encode       0.100     0.100     0.100\n\
             \x20 capture      0.000     0.000     0.000\n\
             \x20 blur         0.800     0.900     0.900 (3 frames)\n\
             \x20 total        1.110     1.210     1.210\n\
             \x20 point 1: upload 0.010 scene 0.200 backdrop 0.000 encode 0.100 \
             capture 0.000 blur 0.700 ms (total 1.010)\n\
             \x20 point 2: upload 0.010 scene 0.200 backdrop 0.000 encode 0.100 \
             capture 0.000 ms (total 0.310)\n\
             \x20 point 3: upload 0.010 scene 0.200 backdrop 0.000 encode 0.100 \
             capture 0.000 blur 0.900 ms (total 1.210)\n\
             \x20 point 4: upload 0.010 scene 0.200 backdrop 0.000 encode 0.100 \
             capture 0.000 blur 0.800 ms (total 1.110)\n"
        );
    }

    /// m4-plan G7, G8: the markers, one line per effect, and the budget's windows.
    #[test]
    fn effects_are_one_line_each() {
        use koke_ipc::reply::{BudgetWindow, EffectState, Effects, OutputBlur};

        let state = |name: &str, trial: &str, reverted: Option<&str>| EffectState {
            name: name.into(),
            trial: trial.into(),
            reverted: reverted.map(Into::into),
        };
        let payload = value(Response::ok(&Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: "exe-1-2-3-4.000000005".into(),
            effects: vec![
                state("zap", "proven", None),
                state("expo", "quarantined", None),
                state("cube", "untried", Some("layer")),
            ],
            windows: vec![
                BudgetWindow {
                    pass: "layer".into(),
                    output: String::new(),
                    declaration: String::new(),
                    budget_ns: 2_000_000,
                    submissions: 30,
                    over: 2,
                },
                BudgetWindow {
                    pass: "post".into(),
                    output: "DP-2".into(),
                    declaration: String::new(),
                    budget_ns: 1_000_000,
                    submissions: 5,
                    over: 0,
                },
            ],
            blur: vec![
                OutputBlur {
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
                OutputBlur {
                    output: "DP-4".into(),
                    state: "probe".into(),
                    reason: None,
                    cooling_left_ms: None,
                    next_cooling_ms: 10_000,
                    blurs: 1,
                    reuses: 0,
                    batches: 1,
                    past_area: 0,
                    past_area_total: 0,
                    past_area_kept: 0,
                    mapped: 0,
                    mapped_total: 0,
                },
            ],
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
        }));
        let text = reply(&Request::EffectsStatus, payload.clone()).unwrap();
        assert_eq!(
            text,
            "trial markers: on (build exe-1-2-3-4.000000005)\n\
             effect        trial        budget\n\
             zap           proven       -\n\
             expo          quarantined  -\n\
             cube          untried      sent back (layer)\n\
             budget windows (the latest 2 s; an overrun is twice the budget):\n\
             \x20 layer     device   budget 2.000 ms: 30 submissions, 2 over\n\
             \x20 post      DP-2     budget 1.000 ms: 5 submissions, 0 over\n\
             blur (each output's glasses):\n\
             \x20 DP-2     fallback (overrun) for 7.25 s more, then a probe; next cooling 20 s; \
             120 blurs in 30 batches, 3400 reuses\n\
             \x20 DP-4     probe (measured again); next cooling 10 s; 1 blurs in 1 batches, \
             0 reuses\n"
        );
        assert_eq!(
            reply(&Request::EffectsReset { effect: None }, payload).unwrap(),
            text
        );

        let off = value(Response::ok(&Effects {
            markers: "off".into(),
            markers_off: "the session has no state directory".into(),
            build: String::new(),
            effects: vec![state("zap", "untried", None)],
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
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![],
        }));
        assert_eq!(
            reply(&Request::EffectsStatus, off).unwrap(),
            "trial markers: off, no heavy effect or user shader runs: the session has no state \
             directory\n\
             effect        trial        budget\n\
             zap           untried      -\n"
        );
    }

    /// Judgment-log 131, 134 (J-10058): an output's glasses past its blur area end its blur
    /// line: those that keep their blur now, and those that draw their tint alone (its latest
    /// frame's and the session's), each once any is; an output with none past it keeps the
    /// line it had.
    #[test]
    fn the_glasses_past_the_blur_area_end_the_outputs_blur_line() {
        use koke_ipc::reply::{Effects, OutputBlur};

        let blur = |output: &str, kept: u64, past_area: u64, past_area_total: u64| OutputBlur {
            output: output.into(),
            state: "enabled".into(),
            reason: None,
            cooling_left_ms: None,
            next_cooling_ms: 10_000,
            blurs: 120,
            reuses: 3400,
            batches: 30,
            past_area,
            past_area_total,
            past_area_kept: kept,
            mapped: 0,
            mapped_total: 0,
        };
        let payload = value(Response::ok(&Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: "b1".into(),
            effects: vec![],
            windows: vec![],
            blur: vec![
                blur("DP-2", 3, 2, 840),
                blur("DP-1", 0, 0, 5),
                blur("DP-3", 4, 0, 0),
                blur("DP-4", 0, 0, 0),
            ],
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
        }));
        let text = reply(&Request::EffectsStatus, payload).unwrap();
        let lines: Vec<&str> = text
            .lines()
            .skip_while(|l| !l.starts_with("blur"))
            .collect();
        assert_eq!(
            lines,
            [
                "blur (each output's glasses):",
                "  DP-2     enabled; next cooling 10 s; 120 blurs in 30 batches, 3400 reuses; \
                 3 glasses past the blur area keep their blur; 2 draw their tint alone now, \
                 840 in the session",
                "  DP-1     enabled; next cooling 10 s; 120 blurs in 30 batches, 3400 reuses; \
                 0 glasses past the blur area draw their tint alone now, 5 in the session",
                "  DP-3     enabled; next cooling 10 s; 120 blurs in 30 batches, 3400 reuses; \
                 4 glasses past the blur area keep their blur",
                "  DP-4     enabled; next cooling 10 s; 120 blurs in 30 batches, 3400 reuses",
            ],
            "{text}"
        );
    }

    /// Judgment-log 136 (J-10237): an output's glasses that blurred where an effect draws their
    /// windows mapped follow its blurs and reuses on its blur line, its latest frame's and the
    /// session's, once any did; before those past its blur area; an output with none keeps the
    /// line it had.
    #[test]
    fn the_glasses_that_blur_under_an_effect_follow_the_outputs_blurs() {
        use koke_ipc::reply::{Effects, OutputBlur};

        let blur = |output: &str, mapped: u64, mapped_total: u64, kept: u64| OutputBlur {
            output: output.into(),
            state: "enabled".into(),
            reason: None,
            cooling_left_ms: None,
            next_cooling_ms: 10_000,
            blurs: 120,
            reuses: 3400,
            batches: 30,
            past_area: 0,
            past_area_total: 0,
            past_area_kept: kept,
            mapped,
            mapped_total,
        };
        let payload = value(Response::ok(&Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: "b1".into(),
            effects: vec![],
            windows: vec![],
            blur: vec![
                blur("DP-2", 2, 61, 3),
                blur("DP-1", 0, 12, 0),
                blur("DP-4", 0, 0, 0),
            ],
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
        }));
        let text = reply(&Request::EffectsStatus, payload).unwrap();
        let lines: Vec<&str> = text
            .lines()
            .skip_while(|l| !l.starts_with("blur"))
            .collect();
        assert_eq!(
            lines,
            [
                "blur (each output's glasses):",
                "  DP-2     enabled; next cooling 10 s; 120 blurs in 30 batches, 3400 reuses; \
                 2 glasses blur under an effect now, 61 in the session; \
                 3 glasses past the blur area keep their blur",
                "  DP-1     enabled; next cooling 10 s; 120 blurs in 30 batches, 3400 reuses; \
                 0 glasses blur under an effect now, 12 in the session",
                "  DP-4     enabled; next cooling 10 s; 120 blurs in 30 batches, 3400 reuses",
            ],
            "{text}"
        );
    }

    /// G5 (m7-plan 4.7): the users' shaders after the effects' table, each by its key with its
    /// state (a rejection's reason), its trial and the user watch's revert, and the hint of the
    /// reset when one is quarantined; the user draws' window with the other GPU ones.
    #[test]
    fn the_user_shaders_are_shown_after_the_effects() {
        use koke_ipc::reply::{BudgetWindow, Effects, ShaderState};

        let shader =
            |key: &str, state: &str, reason: Option<&str>, trial: &str, back: bool| ShaderState {
                key: key.repeat(32),
                state: state.into(),
                reason: reason.map(Into::into),
                trial: trial.into(),
                reverted: back.then(|| "user".into()),
                pipeline: None,
            };
        let payload = value(Response::ok(&Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: "b1".into(),
            effects: vec![],
            windows: vec![BudgetWindow {
                pass: "user".into(),
                output: "DP-2".into(),
                declaration: String::new(),
                budget_ns: 2_000_000,
                submissions: 40,
                over: 3,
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
            shaders: vec![
                shader("0a", "ready", None, "proven", true),
                shader("1b", "rejected", Some("LOOP"), "untried", false),
                shader("2c", "checking", None, "untried", false),
                shader("3d", "quarantined", None, "quarantined", false),
            ],
        }));
        let (a, b, c, d) = (
            "0a".repeat(32),
            "1b".repeat(32),
            "2c".repeat(32),
            "3d".repeat(32),
        );
        assert_eq!(
            reply(&Request::EffectsStatus, payload).unwrap(),
            format!(
                "trial markers: on (build b1)\n\
                 effect        trial        budget\n\
                 user shaders (by the SHA-256 of their declared words):\n\
                 \x20 {a} ready, trial proven, sent back (user)\n\
                 \x20 {b} rejected (LOOP), trial untried\n\
                 \x20 {c} checking, trial untried\n\
                 \x20 {d} quarantined, trial quarantined\n\
                 \x20 a quarantined or sent back shader is tried again after `kokectl effects \
                 reset` (no name)\n\
                 budget windows (the latest 2 s; an overrun is twice the budget):\n\
                 \x20 user      DP-2     budget 2.000 ms: 40 submissions, 3 over\n"
            )
        );
    }

    /// AU-4: without the trial markers no user's shader draws: the header says so, and an
    /// untried shader's trial reads `off (not drawn)` (a ready one's pipeline built or not).
    #[test]
    fn without_the_trial_markers_a_user_shader_is_told_not_drawn() {
        use koke_ipc::reply::{Effects, ShaderState};

        let payload = value(Response::ok(&Effects {
            markers: "off".into(),
            markers_off: "the state directory is read-only".into(),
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
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![ShaderState {
                key: "0a".repeat(32),
                state: "ready".into(),
                reason: None,
                trial: "untried".into(),
                reverted: None,
                pipeline: Some("built".into()),
            }],
        }));
        let a = "0a".repeat(32);
        assert_eq!(
            reply(&Request::EffectsStatus, payload).unwrap(),
            format!(
                "trial markers: off, no heavy effect or user shader runs: the state directory is \
                 read-only\n\
                 effect        trial        budget\n\
                 user shaders (by the SHA-256 of their declared words):\n\
                 \x20 {a} ready, pipeline built, trial off (not drawn)\n"
            )
        );
    }

    /// G5's WIRE (J-7231): a ready shader's line says whether its pipeline is built or still
    /// pending.
    #[test]
    fn a_ready_shaders_line_tells_its_pipeline() {
        use koke_ipc::reply::{Effects, ShaderState};

        let shader = |key: &str, pipeline: Option<&str>| ShaderState {
            key: key.repeat(32),
            state: "ready".into(),
            reason: None,
            trial: "trying".into(),
            reverted: None,
            pipeline: pipeline.map(Into::into),
        };
        let payload = value(Response::ok(&Effects {
            markers: "on".into(),
            markers_off: String::new(),
            build: "b1".into(),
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
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![shader("0a", Some("built")), shader("1b", Some("pending"))],
        }));
        let (a, b) = ("0a".repeat(32), "1b".repeat(32));
        assert_eq!(
            reply(&Request::EffectsStatus, payload).unwrap(),
            format!(
                "trial markers: on (build b1)\n\
                 effect        trial        budget\n\
                 user shaders (by the SHA-256 of their declared words):\n\
                 \x20 {a} ready, pipeline built, trial trying\n\
                 \x20 {b} ready, pipeline pending, trial trying\n"
            )
        );
    }

    /// m7-plan 4.5 (S3): where the simulations come from, and each declared one with kokeWM's
    /// revision, the default package's mark and why it is stopped (the CPU watch, or a value
    /// not finite); m7-plan 4.11: the windows the catch-up cap jumped to rest (J-6520).
    #[test]
    fn the_declared_simulations_are_shown_with_their_stops() {
        use koke_ipc::reply::{Effects, SimulationState};

        let simulation =
            |id: u32, revision: u64, default: bool, stopped: Option<&str>| SimulationState {
                id,
                revision,
                default_package: default,
                stopped: stopped.map(Into::into),
                off_by_config: None,
            };
        let payload = value(Response::ok(&Effects {
            markers: "bypassed".into(),
            markers_off: String::new(),
            build: String::new(),
            effects: vec![],
            windows: vec![],
            blur: vec![],
            stopped: vec![],
            source: String::new(),
            copy: None,
            simulation_source: "declared".into(),
            simulations: vec![
                simulation(1, 2, true, None),
                simulation(2, 1, false, Some("cpu")),
                simulation(3, 4, false, Some("not finite")),
            ],
            forced_rests: 2,
            overview_sends: 0,
            overview_sends_not_sent: 0,
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![],
        }));
        assert_eq!(
            reply(&Request::EffectsStatus, payload).unwrap(),
            "trial markers: bypassed (--debug-no-trial-markers)\n\
             simulations from: declared (the policy's)\n\
             \x20 simulation 1 r2 (default): runs\n\
             \x20 simulation 2 r1: stopped (cpu)\n\
             \x20 simulation 3 r4: stopped (not finite)\n\
             \x20 a stopped simulation comes back with `kokectl effects reset` (no name) or a \
             config reload\n\
             \x20 forced to rest by the catch-up cap: 2 windows\n\
             effect        trial        budget\n"
        );
    }

    /// O1 (m7-plan 4.6): the declared overview modes, where they come from, each with its
    /// revision, source and draw paths, a stop, and an id whose last declaration was refused;
    /// a set of the policy's that holds none is told so, and none from an older kokeWM.
    #[test]
    fn the_declared_overview_modes_are_shown_with_their_refusals_and_stops() {
        use koke_ipc::reply::{Effects, OverviewModeOpen, OverviewModeState};

        let effects = |source: &str, overviews: Vec<OverviewModeState>| Effects {
            markers: "bypassed".into(),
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
            overview_source: source.into(),
            overviews,
            shaders: vec![],
        };
        let mode =
            |id: u32, revision: Option<u64>, source: &str, paths: &[&str]| OverviewModeState {
                id,
                revision,
                default_package: false,
                source: source.into(),
                draw_paths: paths.iter().map(|p| (*p).to_owned()).collect(),
                refused: None,
                stopped: None,
                open: None,
            };
        let mut cube = mode(1, Some(2), "group_row", &["cube"]);
        cube.default_package = true;
        cube.open = Some(OverviewModeOpen {
            output: "DP-2".into(),
            phase: "active".into(),
        });
        let mut stopped = mode(2, Some(1), "group_grid", &["expo"]);
        stopped.stopped = Some("cpu".into());
        let in_place = mode(3, Some(1), "shown_output_windows", &[]);
        let mut refused = mode(4, Some(3), "output_windows", &["switcher"]);
        refused.refused = Some("the frame program costs 9000 units".into());
        let mut never = mode(5, None, "", &[]);
        never.refused = Some("no frame program".into());
        let payload = value(Response::ok(&effects(
            "declared",
            vec![cube, stopped, in_place, refused, never],
        )));
        assert_eq!(
            reply(&Request::EffectsStatus, payload).unwrap(),
            "trial markers: bypassed (--debug-no-trial-markers)\n\
             overview modes from: declared (the policy's)\n\
             \x20 overview mode 1 r2 (default): group_row, draws cube, open on DP-2 (active)\n\
             \x20 overview mode 2 r1: group_grid, draws expo, stopped (cpu)\n\
             \x20 overview mode 3 r1: shown_output_windows, draws in place\n\
             \x20 overview mode 4 r3: output_windows, draws switcher, its last declaration \
             refused (the frame program costs 9000 units)\n\
             \x20 overview mode 5: refused (no frame program)\n\
             \x20 a stopped overview mode comes back with `kokectl effects reset` (no name) or \
             a config reload\n\
             effect        trial        budget\n"
        );
        let none = value(Response::ok(&effects("declared", vec![])));
        assert_eq!(
            reply(&Request::EffectsStatus, none).unwrap(),
            "trial markers: bypassed (--debug-no-trial-markers)\n\
             overview modes from: declared (the policy's): none declared\n\
             effect        trial        budget\n"
        );
        let older = value(Response::ok(&effects("", vec![])));
        assert_eq!(
            reply(&Request::EffectsStatus, older).unwrap(),
            "trial markers: bypassed (--debug-no-trial-markers)\n\
             effect        trial        budget\n"
        );
        // O4: no declared mode and no copy once the built-ins are retired (m7-plan 4.8).
        let emergency = value(Response::ok(&effects("emergency", vec![])));
        assert_eq!(
            reply(&Request::EffectsStatus, emergency).unwrap(),
            "trial markers: bypassed (--debug-no-trial-markers)\n\
             overview modes from: emergency (no declared mode and no copy: no overview mode \
             opens)\n\
             effect        trial        budget\n"
        );
    }

    /// M8's sends (m8-plan 3.3): the overview section tells the sends (one per send, its
    /// window's family with it, into another workspace or within its own) and those the check
    /// just before did not send, nothing while there is none.
    #[test]
    fn the_overview_s_sends_are_told_with_those_not_sent() {
        use koke_ipc::reply::{Effects, OverviewModeState};

        let effects = |sends: u64, not_sent: u64| Effects {
            markers: "bypassed".into(),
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
            overview_sends: sends,
            overview_sends_not_sent: not_sent,
            overview_source: "declared".into(),
            overviews: vec![OverviewModeState {
                id: 1,
                revision: Some(1),
                default_package: true,
                source: "group_grid".into(),
                draw_paths: vec!["expo".into()],
                refused: None,
                stopped: None,
                open: None,
            }],
            shaders: vec![],
        };
        let mode = "trial markers: bypassed (--debug-no-trial-markers)\n\
                    overview modes from: declared (the policy's)\n\
                    \x20 overview mode 1 r1 (default): group_grid, draws expo\n";
        assert_eq!(
            reply(&Request::EffectsStatus, value(Response::ok(&effects(3, 1)))).unwrap(),
            format!(
                "{mode}\
                 \x20 overview sends: 3 (each moved a window and its family into another \
                 workspace or within its own; 1 not sent: the window went or left the output, or \
                 the workspace left the grid)\n\
                 effect        trial        budget\n"
            )
        );
        assert_eq!(
            reply(&Request::EffectsStatus, value(Response::ok(&effects(0, 0)))).unwrap(),
            format!("{mode}effect        trial        budget\n")
        );
    }

    /// AU-3: a simulation whose every rule config.toml turns off is told off with the value
    /// that does it, and a set of the policy's that holds none is told so.
    #[test]
    fn a_simulation_off_by_config_and_an_empty_declared_set_are_told() {
        use koke_ipc::reply::{Effects, SimulationState};

        let effects = |simulations: Vec<SimulationState>| Effects {
            markers: "bypassed".into(),
            markers_off: String::new(),
            build: String::new(),
            effects: vec![],
            windows: vec![],
            blur: vec![],
            stopped: vec![],
            source: String::new(),
            copy: None,
            simulation_source: "declared".into(),
            simulations,
            forced_rests: 0,
            overview_sends: 0,
            overview_sends_not_sent: 0,
            overview_source: String::new(),
            overviews: vec![],
            shaders: vec![],
        };
        let off = effects(vec![SimulationState {
            id: 1,
            revision: 1,
            default_package: true,
            stopped: None,
            off_by_config: Some("effects.wobbly.enabled".into()),
        }]);
        assert_eq!(
            reply(&Request::EffectsStatus, value(Response::ok(&off))).unwrap(),
            "trial markers: bypassed (--debug-no-trial-markers)\n\
             simulations from: declared (the policy's)\n\
             \x20 simulation 1 r1 (default): off (effects.wobbly.enabled = false)\n\
             effect        trial        budget\n"
        );
        assert_eq!(
            reply(
                &Request::EffectsStatus,
                value(Response::ok(&effects(vec![])))
            )
            .unwrap(),
            "trial markers: bypassed (--debug-no-trial-markers)\n\
             simulations from: declared (the policy's): none declared\n\
             effect        trial        budget\n"
        );
    }

    /// m7-plan 4.11 (AU-2): the CPU watch's windows by their declarations under their own
    /// header, the declarations it stopped (a default effect with the built-in it stands for),
    /// where the effects come from and kokeWM's declared copy.
    #[test]
    fn the_cpu_watch_shows_its_windows_and_stops() {
        use koke_ipc::reply::{BudgetWindow, DeclaredCopy, Effects, StoppedDeclaration};

        let stop = |id: u32, stands_for: Option<&str>| StoppedDeclaration {
            kind: "effect".into(),
            id,
            revision: 2,
            reason: "cpu".into(),
            median_ns: 61_000,
            longest_ns: 90_000,
            stands_for: stands_for.map(Into::into),
        };
        let payload = value(Response::ok(&Effects {
            markers: "bypassed".into(),
            markers_off: String::new(),
            build: String::new(),
            effects: vec![],
            windows: vec![
                BudgetWindow {
                    pass: "post".into(),
                    output: "DP-2".into(),
                    declaration: String::new(),
                    budget_ns: 1_000_000,
                    submissions: 5,
                    over: 0,
                },
                BudgetWindow {
                    pass: "cpu".into(),
                    output: String::new(),
                    declaration: "effect 3 r2".into(),
                    budget_ns: 50_000,
                    submissions: 40,
                    over: 24,
                },
            ],
            blur: vec![],
            stopped: vec![stop(3, None), stop(5, Some("slide"))],
            source: "default".into(),
            copy: Some(DeclaredCopy {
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
        }));
        assert_eq!(
            reply(&Request::EffectsStatus, payload).unwrap(),
            "trial markers: bypassed (--debug-no-trial-markers)\n\
             effects from: default (kokeWM's copy of the policy's default tier)\n\
             declared copy: 4096 bytes, 3 writes, 1 unusable, 0 too large, 2 failed\n\
             effect        trial        budget\n\
             budget windows (the latest 2 s; an overrun is twice the budget):\n\
             \x20 post      DP-2     budget 1.000 ms: 5 submissions, 0 over\n\
             budget windows of the CPU watch (the latest 2 s; the budget is the kind's share of \
             a frame on the main thread):\n\
             \x20 effect 3 r2  budget 0.050 ms: 40 frames, 24 over\n\
             stopped by the CPU watch for the session (a reload, `effects reset` or a new \
             revision brings it back):\n\
             \x20 effect 3 r2: cpu, median 0.061 ms, longest 0.090 ms\n\
             \x20 effect 5 r2 (default slide): cpu, median 0.061 ms, longest 0.090 ms\n"
        );
        for (source, copy, said) in [
            (
                "declared",
                Some(DeclaredCopy {
                    disabled: true,
                    bytes: 0,
                    writes: 0,
                    unusable: 0,
                    too_large: 0,
                    failed: 0,
                }),
                "effects from: declared (the policy's)\n\
                 declared copy: off (no writable state directory)\n",
            ),
            (
                "emergency",
                None,
                "effects from: emergency (no declared effect and no copy: transitions at once)\n",
            ),
            ("", None, ""),
        ] {
            let payload = value(Response::ok(&Effects {
                markers: "bypassed".into(),
                markers_off: String::new(),
                build: String::new(),
                effects: vec![],
                windows: vec![],
                blur: vec![],
                stopped: vec![],
                source: source.into(),
                copy,
                simulation_source: String::new(),
                simulations: vec![],
                forced_rests: 0,
                overview_sends: 0,
                overview_sends_not_sent: 0,
                overview_source: String::new(),
                overviews: vec![],
                shaders: vec![],
            }));
            assert_eq!(
                reply(&Request::EffectsStatus, payload).unwrap(),
                format!(
                    "trial markers: bypassed (--debug-no-trial-markers)\n{said}\
                     effect        trial        budget\n"
                ),
                "{source}"
            );
        }
    }

    /// T1: one toplevel a line, its identifier and app_id (an empty app_id shows as `-`);
    /// with `--focused` the identifier alone, for `grim -T "$(kokectl debug toplevels
    /// --focused)"`.
    #[test]
    fn toplevels_are_their_ids_and_app_ids() {
        use koke_ipc::reply::{Toplevel, Toplevels};

        let toplevel = |id: &str, app_id: &str| Toplevel {
            id: id.into(),
            app_id: app_id.into(),
            content_type: "none".into(),
        };
        let game = Toplevel {
            content_type: "game".into(),
            ..toplevel("9f3a01c2.8", "vrrtest")
        };
        let payload = value(Response::ok(&Toplevels {
            toplevels: vec![
                toplevel("9f3a01c2.5", "foot"),
                toplevel("9f3a01c2.7", ""),
                game,
            ],
        }));
        let text = reply(&Request::DebugToplevels { focused: false }, payload).unwrap();
        assert_eq!(
            text,
            "9f3a01c2.5 foot\n9f3a01c2.7 -\n9f3a01c2.8 vrrtest game\n"
        );
        let payload = value(Response::ok(&Toplevels {
            toplevels: vec![toplevel("9f3a01c2.5", "foot")],
        }));
        let text = reply(&Request::DebugToplevels { focused: true }, payload).unwrap();
        assert_eq!(text, "9f3a01c2.5\n");
    }

    /// C4: one capture session a line: its number, what it captures, its sink, its client
    /// (pid and executable), how it shows the cursor, its size and path, its interval (or
    /// `asked`) and its counts; then the bytes of the buffers captures hold.
    #[test]
    fn captures_are_one_session_a_line() {
        use koke_ipc::reply::{CaptureSession, Captures};

        let session = |id, source: &str, target: &str, interval_ns| CaptureSession {
            id,
            source: source.into(),
            target: target.into(),
            sink: "image-copy".into(),
            pid: Some(4242),
            exe: "/usr/bin/grim".into(),
            cursor: "hidden".into(),
            width: 96,
            height: 72,
            path: "shm".into(),
            interval_ns,
            frames: 7,
            missed: 1,
            late: 2,
            hdr_clipped: 3,
            hdr_tonemapped_frames: 4,
        };
        let payload = value(Response::ok(&Captures {
            sessions: vec![
                session(1, "output", "DP-2", None),
                session(2, "toplevel", "9f3a01c2.5", Some(16_666_667)),
            ],
            buffer_bytes: 27648,
        }));
        let text = reply(&Request::DebugCapture, payload).unwrap();
        assert_eq!(
            text,
            "1: output DP-2 image-copy pid 4242 /usr/bin/grim cursor hidden 96x72 shm asked \
             frames 7 missed 1 late 2 hdr_clipped 3 hdr_tonemapped_frames 4\n\
             2: toplevel 9f3a01c2.5 image-copy pid 4242 /usr/bin/grim cursor hidden 96x72 shm \
             every 16.667 ms frames 7 missed 1 late 2 hdr_clipped 3 hdr_tonemapped_frames 4\n\
             buffers 27648 bytes\n"
        );
        let none = value(Response::ok(&Captures {
            sessions: Vec::new(),
            buffer_bytes: 0,
        }));
        assert_eq!(
            reply(&Request::DebugCapture, none).unwrap(),
            "no capture sessions\nbuffers 0 bytes\n"
        );
    }

    /// m5b-plan 7.1, 7.2 (J-3182): one line per surface, which `tty_report::s10` reads.
    #[test]
    fn surfaces_print_one_line_each() {
        use koke_ipc::reply::{
            Chromaticities, SignalLuminance, SurfaceColor, SurfaceDescription,
            SurfaceRepresentation, Surfaces, TargetLuminance,
        };

        let bt2020 = Chromaticities {
            red: [0.708, 0.292],
            green: [0.17, 0.797],
            blue: [0.131, 0.046],
            white: [0.3127, 0.329],
        };
        let unset = SurfaceRepresentation {
            alpha: "premultiplied_electrical".into(),
            coefficients: None,
            range: None,
            chroma_location: None,
        };
        let payload = value(Response::ok(&Surfaces {
            surfaces: vec![
                SurfaceColor {
                    toplevel: "9f3a01c2.5".into(),
                    app_id: "mpv".into(),
                    role: "toplevel".into(),
                    format: Some("AB30".into()),
                    modifier: Some(0x0100_0000_0000_0009),
                    modifier_name: Some("I915_4_TILED".into()),
                    description: Some(SurfaceDescription {
                        tf: "st2084_pq".into(),
                        primaries_named: Some("bt2020".into()),
                        primaries: bt2020,
                        luminance: SignalLuminance {
                            min: 0.005,
                            max: 10000.0,
                            reference: 203.0,
                        },
                        mastering_primaries: Some(bt2020),
                        mastering_luminance: Some(TargetLuminance {
                            min: 0.005,
                            max: 1000.0,
                        }),
                        max_cll: Some(1000.0),
                        max_fall: None,
                    }),
                    representation: unset.clone(),
                    decoded: true,
                    scanout: "composited:color-managed".into(),
                },
                SurfaceColor {
                    toplevel: "9f3a01c2.6".into(),
                    app_id: String::new(),
                    role: "subsurface".into(),
                    format: Some("P010".into()),
                    modifier: Some(0x0100_0000_0000_00ff),
                    modifier_name: None,
                    description: None,
                    representation: SurfaceRepresentation {
                        coefficients: Some("bt2020".into()),
                        range: Some("limited".into()),
                        chroma_location: Some("type_2".into()),
                        ..unset.clone()
                    },
                    decoded: true,
                    scanout: "composited:format".into(),
                },
                SurfaceColor {
                    toplevel: "9f3a01c2.7".into(),
                    app_id: "foot".into(),
                    role: "toplevel".into(),
                    format: None,
                    modifier: None,
                    modifier_name: None,
                    description: None,
                    representation: unset,
                    decoded: false,
                    scanout: "no-buffer".into(),
                },
            ],
        }));
        assert_eq!(
            reply(&Request::DebugSurfaces, payload).unwrap(),
            "9f3a01c2.5 mpv toplevel: format AB30 modifier I915_4_TILED; tf st2084_pq primaries \
             bt2020 luminance 0.005-10000 white 203 mastering R 0.708,0.292 G 0.17,0.797 B \
             0.131,0.046 W 0.3127,0.329 mastering_luminance 0.005-1000 max_cll 1000; alpha \
             premultiplied_electrical coefficients - range - chroma -; decoded; scanout \
             composited:color-managed (SDR8 color check)\n\
             9f3a01c2.6 - subsurface: format P010 modifier 0x1000000000000ff; untagged; alpha \
             premultiplied_electrical coefficients bt2020 range limited chroma type_2; decoded; \
             scanout composited:format (SDR8 color check)\n\
             9f3a01c2.7 foot toplevel: format - modifier -; untagged; alpha \
             premultiplied_electrical coefficients - range - chroma -; as-is; scanout no-buffer (SDR8 color check)\n"
        );
        let none = value(Response::ok(&Surfaces {
            surfaces: Vec::new(),
        }));
        assert_eq!(
            reply(&Request::DebugSurfaces, none).unwrap(),
            "no surfaces\n"
        );
    }

    #[test]
    fn null_prints_nothing_and_other_payloads_print_their_json() {
        assert_eq!(reply(&Request::ConfigReload, Value::Null).unwrap(), "");
        let other = value(Response::ok(&vec![1, 2]));
        assert_eq!(reply(&Request::ImeRestart, other).unwrap(), "[1,2]\n");
    }

    #[test]
    fn a_payload_of_another_shape_is_an_error() {
        let wrong = value(Response::ok(&vec![1, 2]));
        assert!(matches!(
            reply(&Request::Version, wrong),
            Err(IpcError::Malformed(_))
        ));
    }
}

#[cfg(test)]
mod timing_tests {
    use super::reply;
    use koke_ipc::Request;
    use serde_json::json;

    #[test]
    fn future_flip_states_and_early_flips_keep_available_times() {
        let payload = json!({"outputs":[{"name":"DP-1","frames":[
            {"frame":1, "gpu":{"state":"no_work"}, "t_render_ns":2000000,
             "timing":{"state":"newer_state", "t_submit_ns":3000000}},
            {"frame":2, "gpu":{"state":"no_work"}, "t_render_ns":6000000,
             "timing":{"state":"measured", "t_submit_ns":8000000, "t_flip_ns":7000000,
                "interval_ns":4000000, "vrr":true}}
        ]}]});
        let text = reply(&Request::DebugFrames, payload).unwrap();
        assert!(text.contains("flip unknown"), "{text}");
        assert!(
            text.contains("flip measured (VRR), interval 4.000 ms"),
            "{text}"
        );
        assert!(!text.contains("submit→flip"), "{text}");
    }

    #[test]
    fn frames_show_measured_ms_and_the_origin_without_guessing_missing_times() {
        let payload = json!({"outputs":[{"name":"DP-1","frames":[
            {"frame":1, "gpu":{"state":"no_work"}, "t_render_ns":2000000,
             "timing":{"state":"measured", "vrr":false, "t_client_commit_ns":1000000,
                "t_submit_ns":3000000, "t_flip_ns":5500000,
                "commit_to_submit_ns":2000000, "render_to_submit_ns":1000000,
                "submit_to_flip_ns":2500000, "interval_ns":4000000, "target_deviation_ns":-500000}},
            {"frame":2, "gpu":{"state":"pending"}, "t_render_ns":6000000,
             "timing":{"state":"no_timestamp", "t_submit_ns":7000000,
                "render_to_submit_ns":1000000, "vrr":true}}
        ]}]});
        let text = reply(&Request::DebugFrames, payload).unwrap();
        for part in [
            "CLOCK_MONOTONIC",
            "present return",
            "DRM flip",
            "measured intervals",
            "client commit to submit",
            "submit to DRM event",
            "flip interval",
            "(1 frames)",
            "commit→submit 2.000",
            "render→submit 1.000",
            "submit→flip 2.500",
            "interval 4.000",
            "flip−estimated target -0.500",
            "VRR",
            "no timestamp",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
        assert_eq!(text.matches("submit→flip ").count(), 1);
    }

    #[test]
    fn debug_vrr_prints_measured_deadline_error_estimated_cadence_and_lfc_evidence() {
        let payload = json!({"outputs": [{
            "name": "DP-2",
            "vrr_applied": true,
            "vrr_range_mhz": [48000, 144000],
            "toggle_without_modeset": true,
            "async_active": false,
            "limiter": {
                "enabled": true,
                "active": true,
                "effective_cap_mhz": 141000,
                "headroom_mhz": 3000,
                "holds": 4,
                "deadline_error": {
                    "kind": "measured",
                    "origin": "limiter_deadline_error",
                    "unit": "ns",
                    "clock_domain": "CLOCK_MONOTONIC",
                    "samples": 4,
                    "last_ns": 150000,
                    "min_ns": 0,
                    "max_ns": 200000,
                    "p95_abs_ns": 200000,
                    "late_samples": 3,
                    "early_samples": 0
                }
            },
            "lfc": {
                "compensation_enabled": false,
                "active": true,
                "evidence": "inferred",
                "reason": "below_min_hz_inferred",
                "multiplier": 2,
                "driver_guarded": false
            },
            "stability": {
                "mode": "clamp",
                "active": true,
                "reason": "interval_swing",
                "activations": 1,
                "clamped_interval_ns": 15000000,
                "suppress_vrr": false
            },
            "estimated_cadence": {
                "kind": "estimated",
                "unit": "mHz",
                "fresh_scene_fps_mhz": 30000,
                "flip_fps_mhz": 30000
            },
            "counters": {
                "fresh_frames": 60,
                "direct_scanout_fresh_frames": 50,
                "repeat_flips_scheduled": 0,
                "repeat_flips_completed": 0,
                "repeat_flips_cancelled": 0,
                "driver_guard_suppressions": 0,
                "idle_wakeups": 0
            }
        }]});
        let text = reply(&Request::DebugVrr, payload.clone()).unwrap();
        assert!(text.contains("last_non_repeat: async_flip=unknown"));
        assert!(!text.contains("async_totals:"));
        let mut payload = payload;
        payload["outputs"][0]["async_submission"] = json!({
            "frame": 42, "armed_async": true, "requested_async": true,
            "async_flip": false, "requested": 10, "accepted": 9
        });
        let text = reply(&Request::DebugVrr, payload.clone()).unwrap();
        for part in [
            "DP-2: vrr=on",
            "async=off",
            "last_non_repeat: frame=42 armed_async=true requested_async=true async_flip=false\n",
            "async_totals: requested=10 accepted=9",
            "limiter: enabled=true active=true cap=141.000 Hz",
            "deadline_error (measured, limiter_deadline_error, CLOCK_MONOTONIC)",
            "lfc: active=true evidence=inferred reason=below_min_hz_inferred multiplier=2x",
            "stability: mode=clamp active=true reason=interval_swing",
            "cadence (estimated): fresh_scene=30.00 Hz flip=30.00 Hz",
            "fresh_frames=60 direct_scanout=50 repeats_completed=0",
            "repeats_scheduled=0",
        ] {
            assert!(text.contains(part), "missing {part:?} in:\n{text}");
        }
        assert!(!text.to_lowercase().contains("photon"), "{text}");
        payload["outputs"][0]["async_submission"] = json!({
            "frame": 42, "armed_async": false, "requested_async": false,
            "async_flip": false, "reason": "no_async_hint", "requested": 10, "accepted": 9
        });
        let text = reply(&Request::DebugVrr, payload.clone()).unwrap();
        assert!(text.contains(
            "last_non_repeat: frame=42 armed_async=false requested_async=false async_flip=false reason=no_async_hint\n"
        ));
        payload["outputs"][0]["async_submission"] = json!({
            "frame": 43, "armed_async": true, "requested_async": false,
            "async_flip": false, "reason": "unsupported_modifier", "requested": 10, "accepted": 9
        });
        let text = reply(&Request::DebugVrr, payload.clone()).unwrap();
        assert!(text.contains(
            "last_non_repeat: frame=43 armed_async=true requested_async=false async_flip=false reason=unsupported_modifier\n"
        ));

        payload["outputs"][0]["async_submission"] = json!({
            "frame": 44, "armed_async": true, "requested_async": true,
            "async_flip": true, "reason": "accepted", "requested": 11, "accepted": 10
        });
        let text = reply(&Request::DebugVrr, payload).unwrap();
        assert!(text.contains("async=off"));
        assert!(text.contains(
            "last_non_repeat: frame=44 armed_async=true requested_async=true async_flip=true reason=accepted\n"
        ));
    }
}
