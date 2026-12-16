// SPDX-License-Identifier: GPL-3.0-or-later
//! Mesa's Vulkan WSI under kokewm (m5b-plan E1; ADR-029 decisions 30 and 31, J-2535): the
//! WSI test client (kokewm-core's example `wsi_client`, which check-gpu.sh builds and names
//! in `KOKEWM_E2E_WSI_CLIENT`) runs against kokewm's headless backend in the session's
//! sandbox, never against a display of the desktop. It maps a toplevel, asks
//! `vkGetPhysicalDeviceSurfaceFormatsKHR` what the surface offers, creates a swapchain of an
//! HDR format and color space (FIFO, premultiplied α), presents a known pattern
//! ([`Pattern`]) several times and waits until the last frame is presented.
//!
//! Each test checks the formats offered (from kokewm's dmabuf feedback and color-management
//! offers), what the WSI said on the wire (its libwayland log: the version it bound
//! `wp_color_manager_v1` at, the description it made and its identity event, its
//! `set_image_description`, the format of its buffers, its commits and the presentation
//! feedback), and that kokewm's output, captured by grim, shows the pattern as the CPU
//! reference decodes it by that description and adapts it to the SDR output, within a code.
//!
//! The tests are `#[ignore]`d (an outside application on the GPU): the full tier runs them
//! (scripts/e2e-tiers.sh), or `scripts/check-gpu.sh -p kokewm --run-ignored only -E
//! 'test(=ext_wsi::ext_wsi_hdr10_pattern)'`.

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::os::unix::process::CommandExt as _;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use koke_color::{
    BufferFormat, ImageDescription, Luminances, NamedPrimaries, Nits, ParametricParams,
    PrimariesParam, SurfaceColorState, SurfaceDecode, Tf,
};
use kokewm_core::testkit::client::{ColorManagerEvent, ImageDescriptionEvent, ParamsRequest};
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::headless::{HeadlessSession, grim};
use crate::im_wire::{ClientMessage, messages};
use crate::image::{Mismatch, RgbImage};
use crate::kokewm::{Kokewm, Launch, Sandboxed as _};
use crate::pattern_window::BACKGROUND;
use crate::wsi_pattern::{Pattern, on_sdr};

const CLIENT_VAR: &str = "KOKEWM_E2E_WSI_CLIENT";
/// How long the client may take to present its frames (its start, Vulkan with the
/// validation layer, the swapchain), to show them, and to end once asked.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(60);
const SHOWN_TIMEOUT: Duration = Duration::from_secs(10);
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);
/// The frames the client presents.
const FRAMES: u64 = 8;
/// How far a captured code may be from the reference's (as the L3 of m5b-plan W1).
const TOLERANCE: u8 = 1;
/// color-management-v1's feature `extended_target_volume`, which Mesa's
/// `EXTENDED_SRGB_LINEAR` needs (J-2535).
const EXTENDED_TARGET_VOLUME: u32 = 6;
/// DRM's fourcc codes of the client buffers: ABGR2101010 and ABGR16161616F (the α formats,
/// for the premultiplied composite α).
const AB30: u32 = u32::from_le_bytes(*b"AB30");
const AB4H: u32 = u32::from_le_bytes(*b"AB4H");

/// What the client said on its standard output.
#[derive(Debug, Default)]
struct Said {
    lines: Vec<String>,
}

impl Said {
    /// The `surface_format` pairs, as Vulkan names them.
    fn surface_formats(&self) -> Vec<(String, String)> {
        self.lines
            .iter()
            .filter_map(|l| l.strip_prefix("surface_format format="))
            .filter_map(|rest| rest.split_once(" color_space="))
            .map(|(f, c)| (f.to_owned(), c.to_owned()))
            .collect()
    }

    fn offers(&self, format: &str, color_space: &str) -> bool {
        self.surface_formats()
            .iter()
            .any(|(f, c)| f == format && c == color_space)
    }

    fn line(&self, prefix: &str) -> Option<&str> {
        self.lines.iter().find_map(|l| l.strip_prefix(prefix))
    }
}

/// The WSI client, running.
struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    said: Said,
    log: std::path::PathBuf,
}

impl Client {
    /// Starts the client on `kokewm` in `session`: its standard error (its messages and its
    /// libwayland's `WAYLAND_DEBUG`) goes to `wsi_client.log`.
    fn start(
        session: &HeadlessSession,
        kokewm: &Kokewm,
        artifacts: &Artifacts,
        args: &[&str],
    ) -> Self {
        let Some(bin) = std::env::var_os(CLIENT_VAR) else {
            panic!("{CLIENT_VAR} is not set: run e2e through scripts/check-gpu.sh --tier full");
        };
        let log = artifacts.path("wsi_client.log");
        let mut command: Command = session.command(&bin);
        command
            .args(args)
            .arg("--validation")
            .env("WAYLAND_DISPLAY", kokewm.socket())
            .env("WAYLAND_DEBUG", "1")
            .env("VK_LOADER_LAYERS_DISABLE", "~implicit~")
            .envs(std::env::var_os("VK_DRIVER_FILES").map(|v| ("VK_DRIVER_FILES", v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(&log).expect("the client's log"))
            .process_group(0);
        session
            .sandbox()
            .check(&command)
            .unwrap_or_else(|e| panic!("{e}"));
        let mut child = command
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {}: {e}", bin.to_string_lossy()));
        let stdout = child.stdout.take().expect("a pipe");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            stdin: child.stdin.take(),
            child,
            lines,
            said: Said::default(),
            log,
        }
    }

    /// Waits until the client says a line that starts with one of `prefixes` (or ends), and
    /// returns what it said so far.
    fn wait_for(&mut self, prefixes: &[&str]) -> &Said {
        let deadline = Deadline::after(CLIENT_TIMEOUT);
        loop {
            match self.lines.recv_timeout(deadline.remaining()) {
                Ok(line) => {
                    let done = prefixes.iter().any(|p| line.starts_with(p));
                    self.said.lines.push(line);
                    if done {
                        return &self.said;
                    }
                }
                Err(e) => panic!(
                    "the client said no {prefixes:?} ({e}): {:#?}\n{}",
                    self.said.lines,
                    self.log_tail()
                ),
            }
        }
    }

    fn log_tail(&self) -> String {
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        let lines: Vec<&str> = log.lines().filter(|l| !l.starts_with('[')).collect();
        lines[lines.len().saturating_sub(40)..].join("\n")
    }

    /// Ends the client's input and waits for it to end with 0.
    fn finish(mut self) -> Vec<ClientMessage> {
        drop(self.stdin.take());
        let status = poll(EXIT_TIMEOUT, POLL, || self.child.try_wait().transpose());
        let status = status
            .unwrap_or_else(|| panic!("the client did not end within {EXIT_TIMEOUT:?}"))
            .expect("the client's status");
        assert!(
            status.success(),
            "the client ended with {status}: {}",
            self.log_tail()
        );
        messages(&std::fs::read_to_string(&self.log).expect("the client's log"))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// A description Mesa's WSI made: the requests of its creator and its identity event.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Made {
    requests: Vec<ParamsRequest>,
    identity: Option<ImageDescriptionEvent>,
}

/// What the WSI client's libwayland log says Mesa's WSI did with kokewm.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WsiWire {
    /// The version of each bind of `wp_color_manager_v1`.
    manager_versions: Vec<u32>,
    /// The parametric descriptions, in the order of their `create`.
    descriptions: Vec<Made>,
    /// The descriptions `set_image_description` set (indices into `descriptions`).
    set: Vec<usize>,
    /// The fourcc of each buffer of the window's surface (`create_immed`).
    buffer_formats: Vec<u32>,
    /// The window surface's commits with a buffer.
    buffer_commits: usize,
    /// The presentation feedback's `presented` and `discarded` events.
    presented: usize,
    discarded: usize,
}

fn uint(m: &ClientMessage, i: usize) -> u32 {
    m.args
        .get(i)
        .and_then(|a| a.parse().ok())
        .unwrap_or_else(|| panic!("argument {i} of {m:?} is no uint"))
}

fn int(m: &ClientMessage, i: usize) -> i32 {
    m.args
        .get(i)
        .and_then(|a| a.parse().ok())
        .unwrap_or_else(|| panic!("argument {i} of {m:?} is no int"))
}

/// The id of an object argument of libwayland's log (`interface#id`, `new id
/// [unknown]#id`), or `None` (`nil`).
fn object_id(arg: &str) -> Option<u32> {
    arg.rsplit_once('#')?.1.parse().ok()
}

fn object(m: &ClientMessage, i: usize) -> u32 {
    m.args
        .get(i)
        .and_then(|a| object_id(a))
        .unwrap_or_else(|| panic!("argument {i} of {m:?} is no object"))
}

/// The parametric request `m` (a request of `wp_image_description_creator_params_v1`).
fn params_request(m: &ClientMessage) -> ParamsRequest {
    let xy = |m| std::array::from_fn(|i| int(m, i));
    match m.name.as_str() {
        "set_tf_named" => ParamsRequest::TfNamed(uint(m, 0)),
        "set_tf_power" => ParamsRequest::TfPower(uint(m, 0)),
        "set_primaries_named" => ParamsRequest::PrimariesNamed(uint(m, 0)),
        "set_primaries" => ParamsRequest::Primaries(xy(m)),
        "set_luminances" => ParamsRequest::Luminances([uint(m, 0), uint(m, 1), uint(m, 2)]),
        "set_mastering_display_primaries" => ParamsRequest::MasteringPrimaries(xy(m)),
        "set_mastering_luminance" => ParamsRequest::MasteringLuminance([uint(m, 0), uint(m, 1)]),
        "set_max_cll" => ParamsRequest::MaxCll(uint(m, 0)),
        "set_max_fall" => ParamsRequest::MaxFall(uint(m, 0)),
        other => panic!("no parametric request {other}: {m:?}"),
    }
}

/// Reads `messages` (the client's, in order). The window's surface is the first one the
/// client creates (Mesa's WSI makes none of its own on Wayland).
fn wsi_wire(messages: &[ClientMessage]) -> WsiWire {
    let mut wire = WsiWire::default();
    let mut window = None;
    // Object ids come back after a destroy: each map holds the object's latest meaning.
    let mut creators: std::collections::HashMap<u32, Vec<ParamsRequest>> =
        std::collections::HashMap::new();
    let mut descriptions: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    let mut buffers: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
    let mut attached = None;
    for m in messages {
        match (m.sent, m.interface.as_str(), m.name.as_str()) {
            (true, "wl_registry", "bind")
                if m.args.get(1).map(String::as_str) == Some("\"wp_color_manager_v1\"") =>
            {
                wire.manager_versions.push(uint(m, 2));
            }
            (true, "wl_compositor", "create_surface") if window.is_none() => {
                window = Some(object(m, 0));
            }
            (true, "wp_color_manager_v1", "create_parametric_creator") => {
                creators.insert(object(m, 0), Vec::new());
            }
            (true, "wp_image_description_creator_params_v1", "create") => {
                let requests = creators.remove(&m.id).unwrap_or_default();
                descriptions.insert(object(m, 0), wire.descriptions.len());
                wire.descriptions.push(Made {
                    requests,
                    identity: None,
                });
            }
            (true, "wp_image_description_creator_params_v1", _) => {
                creators.entry(m.id).or_default().push(params_request(m));
            }
            (false, "wp_image_description_v1", name) => {
                let Some(&index) = descriptions.get(&m.id) else {
                    continue;
                };
                let event = match name {
                    "ready" => ImageDescriptionEvent::Ready(uint(m, 0)),
                    "ready2" => ImageDescriptionEvent::Ready2(
                        u64::from(uint(m, 0)) << 32 | u64::from(uint(m, 1)),
                    ),
                    "failed" => ImageDescriptionEvent::Failed(uint(m, 0)),
                    _ => continue,
                };
                wire.descriptions[index].identity = Some(event);
            }
            (true, "wp_color_management_surface_v1", "set_image_description") => {
                if let Some(&index) = descriptions.get(&object(m, 0)) {
                    wire.set.push(index);
                }
            }
            (true, "zwp_linux_buffer_params_v1", "create_immed") => {
                buffers.insert(object(m, 0), uint(m, 3));
            }
            (true, "wl_surface", "attach") if Some(m.id) == window => {
                attached = m.args.first().and_then(|a| object_id(a));
            }
            (true, "wl_surface", "commit") if Some(m.id) == window => {
                if let Some(buffer) = attached.take() {
                    wire.buffer_commits += 1;
                    if let Some(&format) = buffers.get(&buffer) {
                        wire.buffer_formats.push(format);
                    }
                }
            }
            (false, "wp_presentation_feedback", "presented") => wire.presented += 1,
            (false, "wp_presentation_feedback", "discarded") => wire.discarded += 1,
            _ => {}
        }
    }
    wire
}

/// The decode of a `format` buffer described by `requests` (named functions and primaries,
/// and luminances, the parametric requests the WSI makes without HDR metadata).
fn decode_of(requests: &[ParamsRequest], format: BufferFormat) -> SurfaceDecode {
    let mut params = ParametricParams {
        light_levels_within_mastering: true,
        ..ParametricParams::default()
    };
    for request in requests {
        match *request {
            ParamsRequest::TfNamed(11) => params.tf = Some(Tf::St2084Pq),
            ParamsRequest::TfNamed(5) => params.tf = Some(Tf::ExtLinear),
            ParamsRequest::PrimariesNamed(1) => {
                params.primaries = Some(PrimariesParam::Named(NamedPrimaries::Srgb));
            }
            ParamsRequest::PrimariesNamed(6) => {
                params.primaries = Some(PrimariesParam::Named(NamedPrimaries::Bt2020));
            }
            ParamsRequest::Luminances([min, max, reference]) => {
                let nits = |v: f64| Nits::new(v).expect("a luminance");
                params.luminances = Some(
                    Luminances::new(
                        nits(f64::from(min) / 10000.0),
                        nits(f64::from(max)),
                        nits(f64::from(reference)),
                    )
                    .expect("luminances"),
                );
            }
            other => panic!("the reference reads no {other:?}"),
        }
    }
    let description = ImageDescription::parametric(params).expect("the WSI's description");
    SurfaceDecode::from_state(&SurfaceColorState {
        description: Some(description),
        ..SurfaceColorState::untagged(format)
    })
    .expect("a decode")
}

/// What one test asks of the WSI.
struct Case {
    format: &'static str,
    color_space: &'static str,
    /// A pair the surface must not offer.
    absent: Option<(&'static str, &'static str)>,
    buffer_format: BufferFormat,
    fourcc: u32,
    pattern: Pattern,
    /// The parametric requests of the description the WSI is to make, in any order.
    requests: Vec<ParamsRequest>,
}

/// Whether `screen` shows `expected` (alone on the background), each code within
/// [`TOLERANCE`]; else the worst pixel, named by `pattern`.
fn shows(screen: &RgbImage, expected: &RgbImage, pattern: &Pattern) -> Result<(), String> {
    let drawn = screen
        .bounding_box(BACKGROUND)
        .ok_or("the capture is all background")?;
    if (drawn.w, drawn.h) != (expected.width(), expected.height()) {
        return Err(format!(
            "the drawn part is {drawn:?}, not the window's {}x{}",
            expected.width(),
            expected.height()
        ));
    }
    let mut worst: Option<(u8, Mismatch)> = None;
    for y in 0..drawn.h {
        for x in 0..drawn.w {
            let (found, expected) = (screen.pixel(drawn.x + x, drawn.y + y), expected.pixel(x, y));
            let d = (0..3)
                .map(|i| found[i].abs_diff(expected[i]))
                .max()
                .unwrap_or(0);
            if worst.is_none_or(|(w, _)| d > w) {
                let at = (x, y);
                worst = Some((
                    d,
                    Mismatch {
                        at,
                        found,
                        expected,
                    },
                ));
            }
        }
    }
    match worst {
        Some((
            d,
            Mismatch {
                at: (x, y),
                found,
                expected,
            },
        )) if d > TOLERANCE => Err(format!(
            "{d} codes off at ({x}, {y}) of the window ({}): {found:?} instead of {expected:?}",
            pattern.name_at(x, y)
        )),
        _ => Ok(()),
    }
}

/// Starts kokewm's headless backend and the WSI client of the case `choose` makes of the
/// features kokewm offers `wp_color_manager_v1` at version 1 (as Mesa binds it), and checks
/// what the client is offered and does and what kokewm shows.
fn run(name: &'static str, choose: impl FnOnce(&[u32]) -> Case) {
    let artifacts = Artifacts::new(name);
    let session = HeadlessSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        "640x480@60",
        "--validation",
        "fatal",
        "--census-check",
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);
    let case = choose(&offered_features(&kokewm));

    let texels = artifacts.path("pattern.bin");
    std::fs::write(&texels, case.pattern.texels()).expect("the pattern's texels");
    let (w, h) = case.pattern.extent();
    let extent = format!("{w}x{h}");
    let frames = FRAMES.to_string();
    let mut client = Client::start(
        &session,
        &kokewm,
        &artifacts,
        &[
            "--format",
            case.format,
            "--color-space",
            case.color_space,
            "--extent",
            &extent,
            "--texels",
            texels.to_str().expect("a UTF-8 path"),
            "--frames",
            &frames,
        ],
    );
    let said = client.wait_for(&["presented ", "missing"]);
    let offered = said.surface_formats();
    artifacts.write("surface_formats.txt", format!("{offered:#?}\n"));
    assert!(
        said.offers(case.format, case.color_space),
        "the surface offers no {} in {}: {offered:#?}",
        case.format,
        case.color_space
    );
    if let Some((format, color_space)) = case.absent {
        assert!(
            !said.offers(format, color_space),
            "the surface offers {format} in {color_space}: {offered:#?}"
        );
    }
    assert_eq!(
        said.line("presented "),
        Some(format!("frames={FRAMES} last_waited=true").as_str()),
        "the presents and the wait for the last one's presentation"
    );

    // kokewm shows the pattern as the reference reads the description the WSI was to make.
    let decode = decode_of(&case.requests, case.buffer_format);
    let expected = on_sdr(&case.pattern, &decode);
    artifacts.write("expected.ppm", expected.to_ppm());
    let mut last = String::new();
    let shown = poll(SHOWN_TIMEOUT, POLL, || {
        let screen = grim(&session, &kokewm, &artifacts, "capture.ppm");
        shows(&screen, &expected, &case.pattern)
            .map_err(|e| last = e)
            .ok()
    });
    assert!(shown.is_some(), "kokewm does not show the pattern: {last}");

    let wire = wsi_wire(&client.finish());
    artifacts.write("wsi_wire.txt", format!("{wire:#?}\n"));
    assert!(
        !wire.manager_versions.is_empty(),
        "the WSI bound no color manager"
    );
    let version = *wire.manager_versions.last().expect("a bind");
    let &set = wire
        .set
        .last()
        .expect("the WSI set a description on the surface");
    let made = &wire.descriptions[set];
    let mut requests = made.requests.clone();
    let mut wanted = case.requests.clone();
    requests.sort_by_key(|r| format!("{r:?}"));
    wanted.sort_by_key(|r| format!("{r:?}"));
    assert_eq!(requests, wanted, "the surface's description");
    match made.identity {
        Some(ImageDescriptionEvent::Ready(id)) if version == 1 => assert_ne!(id, 0),
        Some(ImageDescriptionEvent::Ready2(id)) if version > 1 => assert_ne!(id, 0),
        ref other => panic!("v{version}: the description's identity event is {other:?}"),
    }
    assert!(
        !wire.buffer_formats.is_empty() && wire.buffer_formats.iter().all(|&f| f == case.fourcc),
        "the window's buffers: {:x?}",
        wire.buffer_formats
    );
    assert_eq!(
        wire.buffer_commits,
        usize::try_from(FRAMES).expect("a count"),
        "a commit of a buffer for each present"
    );
    // FIFO with wp_fifo_v1's barriers: kokewm presents every frame, none is replaced.
    assert_eq!(
        (wire.presented, wire.discarded),
        (wire.buffer_commits, 0),
        "the presentation feedback: presented and discarded"
    );

    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// The features kokewm offers a `wp_color_manager_v1` bound at version 1.
fn offered_features(kokewm: &Kokewm) -> Vec<u32> {
    let mut client = kokewm.connect();
    let manager = client.bind_color_manager(1).expect("a manager");
    let done = poll(SHOWN_TIMEOUT, POLL, || {
        client.roundtrip_blocking().expect("a roundtrip");
        (client.color_manager_events(manager).last() == Some(&ColorManagerEvent::Done))
            .then_some(())
    });
    assert!(done.is_some(), "the manager's offers");
    client
        .color_manager_events(manager)
        .iter()
        .filter_map(|e| match e {
            ColorManagerEvent::Feature(f) => Some(*f),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "Mesa's WSI on the GPU: the full tier (scripts/e2e-tiers.sh)"]
fn ext_wsi_hdr10_pattern() {
    run("ext_wsi_hdr10_pattern", |_| Case {
        format: "A2B10G10R10_UNORM_PACK32",
        color_space: "HDR10_ST2084_EXT",
        absent: None,
        buffer_format: BufferFormat::Unorm10Rgb,
        fourcc: AB30,
        pattern: Pattern::hdr10(),
        requests: vec![ParamsRequest::TfNamed(11), ParamsRequest::PrimariesNamed(6)],
    });
}

#[test]
#[ignore = "Mesa's WSI on the GPU: the full tier (scripts/e2e-tiers.sh)"]
fn ext_wsi_scrgb_pattern() {
    run("ext_wsi_scrgb_pattern", |features| {
        // Mesa's EXTENDED_SRGB_LINEAR goes with extended_target_volume (J-2535): until kokewm
        // offers it, the half floats go through BT709_LINEAR, which kokewm reads as the same
        // ext_linear on BT.709 with its values beyond [0, 1] kept.
        let extended = features.contains(&EXTENDED_TARGET_VOLUME);
        let scrgb = ("R16G16B16A16_SFLOAT", "EXTENDED_SRGB_LINEAR_EXT");
        Case {
            format: "R16G16B16A16_SFLOAT",
            color_space: if extended {
                scrgb.1
            } else {
                "BT709_LINEAR_EXT"
            },
            absent: (!extended).then_some(scrgb),
            buffer_format: BufferFormat::Float16Rgb,
            fourcc: AB4H,
            pattern: Pattern::linear_half_float(),
            requests: vec![ParamsRequest::TfNamed(5), ParamsRequest::PrimariesNamed(1)],
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
[1.0] {Default Queue}  -> wl_compositor#4.create_surface(new id wl_surface#7)
[1.1] {mesa formats query}  -> wl_registry#5.bind(30, \"wp_color_manager_v1\", 1, new id [unknown]#10)
[1.2] {mesa wsi}  -> wl_registry#9.bind(30, \"wp_color_manager_v1\", 1, new id [unknown]#11)
[1.3] {mesa wsi}  -> wp_color_manager_v1#11.get_surface(new id wp_color_management_surface_v1#12, wl_surface#7)
[1.4] {mesa wsi}  -> wp_color_manager_v1#11.create_parametric_creator(new id wp_image_description_creator_params_v1#13)
[1.5] {mesa wsi}  -> wp_image_description_creator_params_v1#13.set_primaries_named(6)
[1.6] {mesa wsi}  -> wp_image_description_creator_params_v1#13.set_tf_named(11)
[1.7] {mesa wsi}  -> wp_image_description_creator_params_v1#13.create(new id wp_image_description_v1#14)
[1.8] {mesa wsi} wp_image_description_v1#14.ready(5)
[1.9] {mesa wsi}  -> zwp_linux_buffer_params_v1#15.create_immed(new id wl_buffer#16, 56, 56, 808665665, 0)
[2.0] {mesa wsi}  -> wp_color_management_surface_v1#12.set_image_description(wp_image_description_v1#14, 0)
[2.1] {mesa wsi}  -> wl_surface#7.attach(wl_buffer#16, 0, 0)
[2.2] {mesa wsi}  -> wp_presentation#17.feedback(wl_surface#7, new id wp_presentation_feedback#18)
[2.3] {mesa wsi}  -> wl_surface#7.commit()
[2.4] {mesa wsi}  -> wl_surface#7.commit()
[2.5] {mesa wsi} wp_presentation_feedback#18.presented(0, 1, 2, 3, 4, 5, 6)
[2.6] {mesa wsi} wp_presentation_feedback#19.discarded()
";

    #[test]
    fn the_wire_says_what_the_wsi_bound_made_set_and_presented() {
        let wire = wsi_wire(&messages(LOG));
        assert_eq!(
            wire,
            WsiWire {
                manager_versions: vec![1, 1],
                descriptions: vec![Made {
                    requests: vec![ParamsRequest::PrimariesNamed(6), ParamsRequest::TfNamed(11)],
                    identity: Some(ImageDescriptionEvent::Ready(5)),
                }],
                set: vec![0],
                buffer_formats: vec![AB30],
                buffer_commits: 1,
                presented: 1,
                discarded: 1,
            }
        );
    }

    #[test]
    fn the_reference_decodes_the_wsis_description() {
        let decode = decode_of(
            &[ParamsRequest::TfNamed(11), ParamsRequest::PrimariesNamed(6)],
            BufferFormat::Unorm10Rgb,
        );
        assert_eq!(decode.tf(), Tf::St2084Pq);
        let linear = decode_of(
            &[
                ParamsRequest::PrimariesNamed(1),
                ParamsRequest::TfNamed(5),
                ParamsRequest::Luminances([0, 80, 80]),
            ],
            BufferFormat::Float16Rgb,
        );
        assert_eq!(linear.tf(), Tf::ExtLinear);
    }

    #[test]
    fn the_buffer_formats_are_drms() {
        assert_eq!(AB30, 0x3033_4241);
        assert_eq!(AB4H, 0x4834_4241);
    }
}
