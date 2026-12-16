// SPDX-License-Identifier: GPL-3.0-or-later
//! The WSI test client (m5b-plan E1): a Vulkan application of Mesa's Wayland WSI, which
//! e2e's `ext_wsi` runs against the headless kokewm under test (never against the user's
//! display: it connects to the `WAYLAND_DISPLAY` it is given, inside the test's sandbox).
//! It maps a toplevel, asks `vkGetPhysicalDeviceSurfaceFormatsKHR` what the surface offers,
//! creates a swapchain of the format and color space it is told (FIFO, premultiplied α),
//! presents a picture of the texels it is given (`--texels`), or of the known pattern
//! (`testkit::wsi_pattern`) stretched over its extent (`--pattern hdr10|linear-half-float`,
//! S10's s10-wsi), `--frames` times and waits until the last one is presented, then keeps the
//! window until its standard input ends.
//!
//! ```text
//! wsi_client --format A2B10G10R10_UNORM_PACK32 --color-space HDR10_ST2084_EXT \
//!     --extent 96x64 (--texels pattern.bin | --pattern hdr10) --frames 8 [--validation]
//! ```
//!
//! For S10 it is built with the subject's build ID, which it embeds and reports, as the
//! session's pre-checks look for it (J-3187):
//!   KOKEWM_BUILD_ID=$(scripts/tty-run.sh --build-id) CARGO_TARGET_DIR=target/tty-subject \
//!     cargo build --offline --locked --profile session -p kokewm-core --features wsi-client \
//!     --example wsi_client
//!
//! It reports on its standard output, a line each: `build id=…`, `device name=…`, `surface_format
//! format=… color_space=…` for each pair offered (Vulkan's names), then `missing` (the
//! pair asked for is not offered: exit 2) or `swapchain images=…` and `presented
//! frames=… last_waited=true|false|unsupported`. At the end it tears everything down and
//! exits with 0, or with 3 when the validation layer (`--validation`) said anything, 1 on
//! any other failure (its reason on standard error).

#[allow(unsafe_code)]
mod vulkan;
mod wayland;

use std::io::{BufRead as _, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ash::vk;
use kokewm_core::testkit::wsi_pattern::Pattern;

use crate::vulkan::{Picture, Presenter, Wsi};
use crate::wayland::Window;

/// The formats and color spaces the client may be asked for (Vulkan's names).
const FORMATS: [vk::Format; 3] = [
    vk::Format::A2B10G10R10_UNORM_PACK32,
    vk::Format::A2R10G10B10_UNORM_PACK32,
    vk::Format::R16G16B16A16_SFLOAT,
];
const COLOR_SPACES: [vk::ColorSpaceKHR; 4] = [
    vk::ColorSpaceKHR::SRGB_NONLINEAR,
    vk::ColorSpaceKHR::HDR10_ST2084_EXT,
    vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT,
    vk::ColorSpaceKHR::BT709_LINEAR_EXT,
];
/// How often the window's events are handled while it waits for its input to end.
const IDLE: Duration = Duration::from_millis(10);
/// Which build this is: `KOKEWM_BUILD_ID` when it was built (`scripts/tty-run.sh --build-id`
/// makes one from the source tree), as kokewm's.
const BUILD_ID: &str = match option_env!("KOKEWM_BUILD_ID") {
    Some(id) => id,
    None => "unknown",
};

struct Args {
    format: vk::Format,
    color_space: vk::ColorSpaceKHR,
    extent: vk::Extent2D,
    texels: Vec<u8>,
    frames: u64,
    validation: bool,
}

/// Where the picture's texels come from.
enum Texels {
    /// A file of them (`--texels`).
    File(Vec<u8>),
    /// The known pattern stretched over the extent (`--pattern`).
    Pattern(Pattern),
}

fn named<T: std::fmt::Debug + Copy>(all: &[T], name: &str) -> Result<T, String> {
    all.iter()
        .copied()
        .find(|v| format!("{v:?}") == name)
        .ok_or_else(|| format!("unknown: {name} (known: {all:?})"))
}

fn parse() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let (mut format, mut color_space, mut extent, mut texels, mut frames) =
        (None, None, None, None, None);
    let mut validation = false;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--format" => format = Some(named(&FORMATS, &value()?)?),
            "--color-space" => color_space = Some(named(&COLOR_SPACES, &value()?)?),
            "--extent" => {
                let value = value()?;
                let (w, h) = value.split_once('x').ok_or("--extent is WxH")?;
                let side = |s: &str| s.parse::<u32>().map_err(|e| format!("--extent: {e}"));
                extent = Some(vk::Extent2D {
                    width: side(w)?,
                    height: side(h)?,
                });
            }
            "--texels" => {
                let path = value()?;
                texels = Some(Texels::File(
                    std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?,
                ));
            }
            "--pattern" => {
                let name = value()?;
                texels = Some(Texels::Pattern(
                    Pattern::named(&name).ok_or(format!("no pattern {name}"))?,
                ));
            }
            "--frames" => frames = Some(value()?.parse().map_err(|e| format!("--frames: {e}"))?),
            "--validation" => validation = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let extent: vk::Extent2D = extent.ok_or("no --extent")?;
    let args = Args {
        format: format.ok_or("no --format")?,
        color_space: color_space.ok_or("no --color-space")?,
        extent,
        texels: match texels.ok_or("no --texels or --pattern")? {
            Texels::File(bytes) => bytes,
            Texels::Pattern(pattern) => pattern.stretched(extent.width, extent.height),
        },
        frames: frames.ok_or("no --frames")?,
        validation,
    };
    let bytes = if args.format == vk::Format::R16G16B16A16_SFLOAT {
        8
    } else {
        4
    };
    let texels = u64::from(args.extent.width) * u64::from(args.extent.height) * bytes;
    if u64::try_from(args.texels.len()) != Ok(texels) || texels == 0 {
        return Err(format!(
            "--texels has {} bytes, not the {texels} of {:?} in {:?}",
            args.texels.len(),
            args.extent,
            args.format
        ));
    }
    Ok(args)
}

fn report(line: &str) {
    let mut out = std::io::stdout().lock();
    // A test that stopped reading has failed already.
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// Ends when the standard input does (the test is done with the window).
fn watch_input() -> Arc<AtomicBool> {
    let ended = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ended);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            if line.is_err() {
                break;
            }
        }
        flag.store(true, Ordering::Relaxed);
    });
    ended
}

fn run(args: &Args) -> Result<u8, String> {
    report(&format!("build id={BUILD_ID}"));
    let ended = watch_input();
    let window = Window::open("kokewm-wsi-client")?;
    let handles = window.handles()?;
    let wsi = Wsi::new(handles, args.validation)?;
    report(&format!("device name={}", wsi.device_name()));
    let formats = wsi.surface_formats()?;
    for f in &formats {
        report(&format!(
            "surface_format format={:?} color_space={:?}",
            f.format, f.color_space
        ));
    }
    if !formats
        .iter()
        .any(|f| f.format == args.format && f.color_space == args.color_space)
    {
        report("missing");
        return Ok(2);
    }
    let picture = Picture {
        format: args.format,
        color_space: args.color_space,
        extent: args.extent,
        texels: &args.texels,
    };
    let mut presenter = Presenter::new(&wsi, &picture)?;
    report(&format!("swapchain images={}", presenter.image_count()));
    let presented = presenter.present(args.frames, || window.dispatch())?;
    let waited = presented
        .last_waited
        .map_or("unsupported".to_owned(), |w| w.to_string());
    report(&format!(
        "presented frames={} last_waited={waited}",
        presented.frames
    ));
    while !ended.load(Ordering::Relaxed) {
        window.dispatch()?;
        std::thread::sleep(IDLE);
    }
    drop(presenter);
    drop(wsi);
    let messages = vulkan::validation_messages();
    if messages > 0 {
        eprintln!("wsi_client: the validation layer said {messages} things");
        return Ok(3);
    }
    Ok(0)
}

fn main() -> std::process::ExitCode {
    let result = parse().and_then(|args| run(&args));
    match result {
        Ok(code) => std::process::ExitCode::from(code),
        Err(e) => {
            eprintln!("wsi_client: {e}");
            std::process::ExitCode::from(1)
        }
    }
}
