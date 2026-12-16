// SPDX-License-Identifier: GPL-3.0-or-later
//! mpv on a nested kokewm (m5b-plan 6.1's external-app e2e, `#[ignore]`d for the full tier;
//! 3 の 36): the clips are made for the test by ffmpeg in its artifacts (a still picture of
//! flat blocks, a second long), mpv plays the first frame paused, and its protocol traffic
//! (`WAYLAND_DEBUG=1`, `mpv_wire`) says what it sent.
//!
//! - `ext_mpv_vaapi_dmabuf`: `--vo=dmabuf-wayland --hwdec=vaapi` decodes H.264 into NV12 and
//!   HEVC Main 10 (HDR10's tags) into P010 on the render node and sends the dmabufs; the
//!   record keeps each one's modifier, planes and the color-representation set (and the
//!   description) mpv gave its video surface; the screen shows what the CPU reference draws of
//!   ffmpeg's software decode of the same frame read as mpv said, within 2 codes.
//! - `ext_mpv_gpu_next_pq`: `--vo=gpu-next --target-colorspace-hint` shows the HDR10 clip
//!   through Vulkan's WSI, its target set to PQ on BT.2020 (the hint alone follows the
//!   nested output's SDR preferred description, and mpv then asks for an SDR swapchain:
//!   J-3175): no protocol error, its surface's description (Mesa's WSI binds version 1) is
//!   st2084_pq on BT.2020 and was told `ready`, its buffers are 10-bit RGB or half-float, and
//!   the screen shows the window.
//!
//! The nested output is SDR: what an HDR output shows of these (the HDR10 passthrough, the
//! mpv's own adaptation off) is S10's (s10-yuv and s10-hdr on the user's TTY).

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use koke_color::ycbcr::CodeDepth;
use koke_color::{BufferFormat, SurfaceColorState};
use koke_render::reference::YcbcrPicture;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::color_reference::{self as reference, Shows};
use crate::deadline::{output_within, poll};
use crate::image::{Rect, RgbImage};
use crate::mpv_wire::{MpvWire, WireSurface};
use crate::nested_session::{Host, NestedSession};
use crate::pattern_window::BACKGROUND;
use crate::screen;
use crate::sway::HostRenderer;

/// The clips' size: whole macroblocks.
const SIZE: (u32, u32) = (256, 144);
/// How long ffmpeg may take for a clip or a decode.
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(60);
/// How long mpv may take to show its window, and to have sent what the test reads.
const SHOW_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(200);
/// The largest difference a few pixels at the chroma's steps may have (`VideoDiff`).
const OUTLIER_CODES: u8 = 4;
/// The DRM fourccs: NV12, P010, the 10-bit RGB and the half-float formats.
const NV12: u32 = u32::from_le_bytes(*b"NV12");
const P010: u32 = u32::from_le_bytes(*b"P010");
const RGB10_OR_HALF: [u32; 6] = [
    u32::from_le_bytes(*b"AR30"),
    u32::from_le_bytes(*b"XR30"),
    u32::from_le_bytes(*b"AB30"),
    u32::from_le_bytes(*b"XB30"),
    u32::from_le_bytes(*b"AB4H"),
    u32::from_le_bytes(*b"XB4H"),
];
/// The XML's numbers: st2084_pq, bt2020.
const PQ: u32 = 11;
const BT2020: u32 = 6;

/// A clip the test made.
#[derive(Clone, Copy, Debug)]
enum Clip {
    /// H.264 High, 8 bits, BT.709 in limited range: VA-API decodes it into NV12.
    H264,
    /// HEVC Main 10 with HDR10's tags (BT.2020, st2084, limited range, chroma at top-left):
    /// VA-API decodes it into P010.
    Hevc10Hdr10,
}

impl Clip {
    fn name(self) -> &'static str {
        match self {
            Self::H264 => "h264-8bit",
            Self::Hevc10Hdr10 => "hevc-main10-hdr10",
        }
    }

    fn depth(self) -> CodeDepth {
        match self {
            Self::H264 => CodeDepth::Bits8,
            Self::Hevc10Hdr10 => CodeDepth::Bits10,
        }
    }

    /// The picture's codes: 16x16 blocks of distinct Y, Cb and Cr in limited range, none
    /// near black (so that the window is where the screen is not black).
    fn picture(self) -> YcbcrPicture {
        let scale: u16 = match self.depth() {
            CodeDepth::Bits8 => 1,
            CodeDepth::Bits10 => 4,
        };
        let block = |x: u32, y: u32| (x / 16 + (y / 16) * 16) as u16;
        YcbcrPicture::from_fn(
            SIZE,
            self.depth(),
            move |x, y| (80 + (block(x, y) * 37) % 140) * scale,
            move |x, y| {
                let b = block(2 * x, 2 * y);
                [
                    (40 + (b * 53) % 180) * scale,
                    (40 + (b * 71 + 30) % 180) * scale,
                ]
            },
        )
        .expect("a picture")
    }

    /// The raw frame ffmpeg reads (`nv12` or `p010le`), and its pixel format's name.
    fn raw(self) -> (Vec<u8>, &'static str) {
        let [luma, chroma] = self.picture().plane_bytes();
        let format = match self.depth() {
            CodeDepth::Bits8 => "nv12",
            CodeDepth::Bits10 => "p010le",
        };
        ([luma, chroma].concat(), format)
    }

    /// Makes the clip in `artifacts`: a second of the still picture.
    fn make(self, artifacts: &Artifacts) -> PathBuf {
        let (raw, format) = self.raw();
        let frame = artifacts.path(&format!("{}.yuv", self.name()));
        fs::write(&frame, raw).expect("the raw frame");
        let size = format!("{}x{}", SIZE.0, SIZE.1);
        let mut args: Vec<String> = [
            "-nostdin",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            format,
            "-s",
            &size,
            "-r",
            "30",
            "-stream_loop",
            "29",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(["-i".to_owned(), frame.display().to_string()]);
        let (clip, encode): (PathBuf, &[&str]) = match self {
            Self::H264 => (
                artifacts.path("h264-8bit.mp4"),
                &[
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-qp",
                    "4",
                    "-pix_fmt",
                    "yuv420p",
                    "-color_primaries",
                    "bt709",
                    "-color_trc",
                    "bt709",
                    "-colorspace",
                    "bt709",
                    "-color_range",
                    "tv",
                ],
            ),
            Self::Hevc10Hdr10 => (
                artifacts.path("hevc-main10-hdr10.mkv"),
                &[
                    "-c:v",
                    "libx265",
                    "-preset",
                    "ultrafast",
                    "-x265-params",
                    "log-level=error:qp=4:colorprim=bt2020:transfer=smpte2084:\
                     colormatrix=bt2020nc:range=limited:chromaloc=2:max-cll=1000,400",
                    "-pix_fmt",
                    "yuv420p10le",
                    "-color_primaries",
                    "bt2020",
                    "-color_trc",
                    "smpte2084",
                    "-colorspace",
                    "bt2020nc",
                    "-color_range",
                    "tv",
                ],
            ),
        };
        args.extend(encode.iter().map(|&a| a.to_owned()));
        args.push(clip.display().to_string());
        ffmpeg(&args);
        clip
    }

    /// ffmpeg's software decode of the clip's first frame: the codes VA-API decodes too.
    fn decoded(self, clip: &Path, artifacts: &Artifacts) -> YcbcrPicture {
        let out = artifacts.path(&format!("{}-decoded.yuv", self.name()));
        let format = match self.depth() {
            CodeDepth::Bits8 => "nv12",
            CodeDepth::Bits10 => "p010le",
        };
        ffmpeg(
            &[
                "-nostdin",
                "-loglevel",
                "error",
                "-y",
                "-i",
                &clip.display().to_string(),
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                format,
                &out.display().to_string(),
            ]
            .map(str::to_owned),
        );
        let bytes = fs::read(&out).expect("the decoded frame");
        let (w, h) = SIZE;
        let codes: Vec<u16> = match self.depth() {
            CodeDepth::Bits8 => bytes.iter().map(|&b| u16::from(b)).collect(),
            CodeDepth::Bits10 => bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&p| u16::from_le_bytes(p) >> 6)
                .collect(),
        };
        let luma_len = (w * h) as usize;
        assert_eq!(codes.len(), luma_len * 3 / 2, "the decoded frame's size");
        let chroma = codes[luma_len..].as_chunks::<2>().0.to_vec();
        YcbcrPicture::new(SIZE, self.depth(), codes[..luma_len].to_vec(), chroma)
            .expect("the decoded picture")
    }
}

/// Runs ffmpeg with `args`.
///
/// # Panics
/// If it fails or takes longer than [`FFMPEG_TIMEOUT`].
fn ffmpeg(args: &[String]) {
    let output = output_within(Command::new("ffmpeg").args(args), FFMPEG_TIMEOUT)
        .unwrap_or_else(|e| panic!("ffmpeg {args:?}: {e}"));
    assert!(
        output.status.success(),
        "ffmpeg {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// An mpv the test started in a process group of its own; dropping it kills the group.
struct Mpv {
    child: Child,
    log: PathBuf,
}

impl Mpv {
    /// Starts mpv on the nested kokewm of `s` with `options` on `clip`, paused on its first
    /// frame, its standard error (with libwayland's traffic) in `<name>.log`.
    fn start(s: &NestedSession, name: &str, options: &[&str], clip: &Path) -> Self {
        let log = s.artifacts.path(&format!("{name}.log"));
        let stderr = fs::File::create(&log).expect("mpv's log");
        let child = s
            .sway
            .command("mpv")
            .args([
                "--no-config",
                "--msg-level=all=v",
                "--ao=null",
                "--no-audio",
                "--pause",
                "--keep-open=always",
                "--border=no",
                "--osd-level=0",
                "--no-osc",
                "--no-input-default-bindings",
                "--input-vo-keyboard=no",
            ])
            .arg(format!(
                "--log-file={}",
                s.artifacts.path(&format!("{name}-mpv.txt")).display()
            ))
            .args(options)
            .arg(clip)
            .env("WAYLAND_DISPLAY", s.kokewm.socket())
            .env("WAYLAND_DEBUG", "1")
            .stdout(Stdio::null())
            .stderr(stderr)
            .process_group(0)
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start mpv: {e}"));
        Self { child, log }
    }

    /// What mpv's traffic said so far.
    fn wire(&self) -> MpvWire {
        MpvWire::read(&fs::read_to_string(&self.log).unwrap_or_default())
    }

    /// Waits until `ready` takes mpv's traffic: what it took.
    ///
    /// # Panics
    /// If mpv exits first, or `ready` does not take it within [`SHOW_TIMEOUT`].
    fn until<T>(&mut self, what: &str, ready: impl Fn(&MpvWire) -> Option<T>) -> T {
        let found = poll(SHOW_TIMEOUT, POLL, || {
            if let Ok(Some(status)) = self.child.try_wait() {
                panic!("{what}: mpv exited ({status}); see {}", self.log.display());
            }
            ready(&self.wire())
        });
        found.unwrap_or_else(|| panic!("{what}: not within {SHOW_TIMEOUT:?}"))
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        let pid = Pid::from_raw(i32::try_from(self.child.id()).expect("a pid fits in i32"));
        let _ = killpg(pid, Signal::SIGTERM);
        let ended = poll(Duration::from_secs(5), Duration::from_millis(50), || {
            self.child.try_wait().ok().flatten()
        });
        if ended.is_none() {
            let _ = killpg(pid, Signal::SIGKILL);
            let _ = self.child.wait();
        }
    }
}

/// Waits until the screen shows a window of the clips' size: its rectangle.
fn window_on_screen(s: &NestedSession, step: &str) -> (RgbImage, Rect) {
    match screen::wait_until(&s.sway, SHOW_TIMEOUT, |screen| {
        screen
            .bounding_box(BACKGROUND)
            .is_some_and(|r| (r.w, r.h) == SIZE)
    }) {
        Ok(screen) => {
            let rect = screen.bounding_box(BACKGROUND).expect("a window");
            (screen, rect)
        }
        Err(last) => {
            s.artifacts
                .write(&format!("{step}-screen.ppm"), last.to_ppm());
            panic!(
                "{step}: no window of {SIZE:?} on the screen: {:?}",
                last.bounding_box(BACKGROUND)
            );
        }
    }
}

/// How the screen shows the reference picture of a video at its window: the pixels more
/// than 2 codes off, the largest difference, and the pixels drawn outside it.
#[derive(Clone, Copy, Debug)]
struct VideoDiff {
    beyond_two: usize,
    worst: u8,
    pixels: usize,
    outside: usize,
}

impl VideoDiff {
    fn of(screen: &RgbImage, expected: &RgbImage, at: (u32, u32)) -> Self {
        let mut beyond_two = 0;
        let mut worst = 0;
        for y in 0..expected.height() {
            for x in 0..expected.width() {
                let (sx, sy) = (at.0 + x, at.1 + y);
                let off = if sx < screen.width() && sy < screen.height() {
                    let (got, want) = (screen.pixel(sx, sy), expected.pixel(x, y));
                    (0..3).map(|c| got[c].abs_diff(want[c])).max().unwrap_or(0)
                } else {
                    u8::MAX
                };
                worst = worst.max(off);
                beyond_two += usize::from(off > 2);
            }
        }
        Self {
            beyond_two,
            worst,
            pixels: (expected.width() * expected.height()) as usize,
            outside: Shows::of(screen, expected, at).outside,
        }
    }

    /// Within 2 codes (m5b-plan 6.1), but for at most one pixel in a thousand within
    /// [`OUTLIER_CODES`]: the rows where the chroma steps between blocks, whose samples the
    /// GPU's filter interpolates at its own precision and whose saturated colors the decode
    /// and the curve make steep near a code of 0 (J-3174).
    fn is_close(&self) -> bool {
        self.outside == 0 && self.worst <= OUTLIER_CODES && self.beyond_two * 1000 <= self.pixels
    }
}

/// The record of what mpv's video surface was given.
fn record(surface: &WireSurface) -> String {
    format!(
        "dmabuf {:?}\nrepresentation {:?}\ndescription {:?}\n",
        surface.dmabuf, surface.representation, surface.description
    )
}

/// m5b-plan 6.1's `ext_mpv_vaapi_dmabuf`.
#[test]
#[ignore = "an external application (mpv, VA-API on the render node): the full tier, or \
            `scripts/check-gpu.sh -p kokewm --run-ignored only -E 'test(=ext_mpv::ext_mpv_vaapi_dmabuf)'`"]
fn ext_mpv_vaapi_dmabuf() {
    let mut s = NestedSession::start(
        Artifacts::new("ext_mpv_vaapi_dmabuf"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    for (clip, fourcc) in [(Clip::H264, NV12), (Clip::Hevc10Hdr10, P010)] {
        let path = clip.make(&s.artifacts);
        let decoded = clip.decoded(&path, &s.artifacts);
        let name = format!("mpv-{}", clip.name());
        let mut mpv = Mpv::start(
            &s,
            &name,
            &["--vo=dmabuf-wayland", "--hwdec=vaapi", "--hwdec-codecs=all"],
            &path,
        );
        let video = mpv.until("the video's dmabuf", |wire| {
            wire.surfaces_of(&[fourcc]).first().map(|&s| s.clone())
        });
        s.artifacts
            .write(&format!("{name}-record.txt"), record(&video));
        let dmabuf = video.dmabuf.as_ref().expect("a dmabuf");
        assert_eq!(dmabuf.size, SIZE, "{}", record(&video));
        assert_eq!(dmabuf.planes.len(), 2, "{}", record(&video));
        let description = video.description.as_ref().map(|(params, ready)| {
            assert!(ready, "{}: its description is ready", clip.name());
            params
                .description()
                .unwrap_or_else(|| panic!("a description kokeWM takes: {params:?}"))
        });
        let state = SurfaceColorState {
            description,
            representation: video.representation.representation(),
            format: BufferFormat::Ycbcr420(clip.depth()),
        };
        let expected = reference::ycbcr_shown(&decoded, &state);
        let (_, rect) = window_on_screen(&s, &name);
        let found = poll(SHOW_TIMEOUT, POLL, || {
            let screen = screen::capture(&s.sway);
            VideoDiff::of(&screen, &expected, (rect.x, rect.y))
                .is_close()
                .then_some(())
        });
        if found.is_none() {
            let screen = screen::capture(&s.sway);
            s.artifacts
                .write(&format!("{name}-screen.ppm"), screen.to_ppm());
            s.artifacts
                .write(&format!("{name}-expected.ppm"), expected.to_ppm());
            panic!(
                "{}: the video is not the reference's within 2 codes: {:?}; {}",
                clip.name(),
                VideoDiff::of(&screen, &expected, (rect.x, rect.y)),
                record(&video)
            );
        }
        s.artifacts.write(
            &format!("{name}-diff.txt"),
            format!(
                "{:?}\n",
                VideoDiff::of(&screen::capture(&s.sway), &expected, (rect.x, rect.y))
            ),
        );
        let errors = mpv.wire().errors;
        assert!(errors.is_empty(), "{}: {errors:?}", clip.name());
        drop(mpv);
        let cleared = screen::wait_until(&s.sway, SHOW_TIMEOUT, |screen| {
            screen.bounding_box(BACKGROUND).is_none()
        });
        assert!(cleared.is_ok(), "{}: mpv's window stays", clip.name());
    }
    s.close_from_host();
}

/// m5b-plan 6.1's `ext_mpv_gpu_next_pq`.
#[test]
#[ignore = "an external application (mpv, Vulkan's WSI): the full tier, or \
            `scripts/check-gpu.sh -p kokewm --run-ignored only -E 'test(=ext_mpv::ext_mpv_gpu_next_pq)'`"]
fn ext_mpv_gpu_next_pq() {
    let mut s = NestedSession::start(
        Artifacts::new("ext_mpv_gpu_next_pq"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let path = Clip::Hevc10Hdr10.make(&s.artifacts);
    let mut mpv = Mpv::start(
        &s,
        "mpv-gpu-next",
        &[
            "--vo=gpu-next",
            "--gpu-api=vulkan",
            "--gpu-context=waylandvk",
            "--target-colorspace-hint=yes",
            "--target-trc=pq",
            "--target-prim=bt.2020",
            "--hwdec=no",
        ],
        &path,
    );
    let surface = mpv.until("a PQ surface of 10-bit or half-float buffers", |wire| {
        wire.surfaces_of(&RGB10_OR_HALF)
            .into_iter()
            .find(|s| {
                s.description
                    .as_ref()
                    .is_some_and(|(p, _)| p.tf == Some(PQ) && p.primaries == Some(BT2020))
            })
            .cloned()
    });
    s.artifacts
        .write("mpv-gpu-next-record.txt", record(&surface));
    let (_, ready) = surface.description.as_ref().expect("a description");
    assert!(
        ready,
        "the description was told ready: {}",
        record(&surface)
    );
    let (screen, rect) = window_on_screen(&s, "mpv-gpu-next");
    assert!(
        screen.count_not(BACKGROUND, rect) * 2 >= (rect.w * rect.h) as usize,
        "the window shows the clip"
    );
    let errors = mpv.wire().errors;
    assert!(errors.is_empty(), "{errors:?}");
    drop(mpv);
    s.close_from_host();
}
