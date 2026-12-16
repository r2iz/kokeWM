// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan E2 at L3 (4.10, 2.1 の 14; ADR-021, ADR-029): device losses of the TTY mode on
//! the real GPU, with the fake KMS device, while color-managed content is on the screens: a
//! PQ window (BT.2020) and a window of an NV12 dmabuf and one of a half-float dmabuf (each
//! committed once, so the new device imports again the buffer it shows) on HDMI-A-2, and a
//! full-screen PQ window on DP-2 in HDR10. The NV12 and half-float buffers come from another
//! device of the test's (as a decoder's would), filled before they are committed.
//!
//! What each loss must keep (4.10's verdicts): one device (`gpu.devices`), the new device's
//! first flip on every head, no modeset (KMS keeps the screens), the census back at its
//! baseline once the new device has drawn (each YCbCr import's two plane views
//! `gpu.image.plane_views` of the new device's import only), the buffers the screens show
//! not released, and the colors the CPU's: each window's plan, the description ledger, and
//! nothing told to the client (no description event, no `preferred_changed2`, no output
//! description change unless the output's color changed), no protocol error.
//!
//! The losses: ten, half at a submission and half by `kokectl debug gpu-lost`; then once at
//! each failure stage of 4.10's list: a YCbCr import (the import check of a new buffer:
//! after its memory, after its first and after its last plane view), a refused submission,
//! the implicit fences of a frame (their wait, the completion fence's attach), a capture on
//! the tone-mapped path (the refused submission of the frame that carries it, once the server
//! holds it), the middle of an HDR switch, a pause of the session, a hotplug that
//! settles; and each outcome of the quiesce: idle (every one above), a driver loss the kernel
//! retired (rebuilt with `--debug-rebuild-real-loss`), one it did not (exit 1, nothing
//! released), a loss in the next device's start-up check (exit 1, not `FormatsChanged`) and a
//! next device whose check refuses the YCbCr pairs (`FormatsChanged`, exit 1).

use std::os::fd::OwnedFd;

use koke_gpu::testing::{
    GpuTestEnv, LossStage, SimulatedIdleWait, inject_loss_at, inject_loss_at_submission,
    loss_armed, replace_latest_fence, simulate_idle_wait,
};
use koke_gpu::{ExportedDmabuf, SyncFile, census_keys};
use koke_ipc::{Request, Response, Value};
use koke_resource::census::CensusSnapshot;
use smithay::backend::allocator::{Fourcc, Modifier};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use tracing::Level;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::super::heads::desk;
use super::super::{Session, one_line};
use super::{DP2, DP4, MANY_LOSSES, lossy_on};
use crate::app::capture::CaptureSessionInfo;
use crate::app::census_keys::{
    COLOR_IMAGE_DESCRIPTIONS, COLOR_SURFACE_PLANS, FENCE_WAITS, PENDING_DMABUF_IMPORTS,
};
use crate::app::cli::ValidationMode;
use crate::app::color::surface_color_plan;
use crate::app::ipc::answer;
use crate::app::render_device::{CheckFault, fault_next_check};
use crate::output::configure::HeadId;
use crate::testkit::client::{
    BufferState, CaptureFrameState, ClientBuffer, ClientColorFeedback, ClientColorManager,
    ClientImageDescription, ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane,
    ImageDescriptionEvent, OutputColorEvent, ParamsRequest, PreferredEvent, ShmContents,
    TestClient,
};
use crate::testkit::log_capture::capture;
use crate::vk_smithay::testing::{export_rgb, export_ycbcr};

const PERCEPTUAL: u32 = 0;
/// The size of the dmabuf windows' buffers.
const BUFFER: (u32, u32) = (64, 48);
/// The losses of the count (2.1 の 14's L3).
const LOSSES: u64 = 10;
/// The full redraws after a rebuild that draw to every buffer of each head's chain (more
/// than a chain has).
const CHAIN_CYCLE: usize = 4;

/// What the scene's colors are, as the compositor holds them and as the client was told.
#[derive(Clone, Debug, PartialEq)]
struct ColorFacts {
    /// Each window's plan: its revision and its description's 64-bit identity.
    plans: Vec<Option<(u64, Option<u64>)>>,
    descriptions: Vec<Vec<ImageDescriptionEvent>>,
    preferred: Vec<PreferredEvent>,
    /// The descriptions in the ledger and the surfaces with a plan.
    counted: (u64, u64),
}

/// The color windows of one client, and the device that made their dmabufs.
struct ColorWindows {
    client: TestClient,
    pq_window: ClientToplevel,
    yuv_window: ClientToplevel,
    /// The NV12 buffer shown, and the half-float one.
    shown: [ClientBuffer; 2],
    /// Every export the client was given (they outlive the session's buffers).
    exports: Vec<ExportedDmabuf>,
    /// The PQ description, and the preferred description of the PQ window.
    descriptions: [ClientImageDescription; 2],
    feedback: ClientColorFeedback,
}

/// The NV12 picture of the dmabuf windows: a Y ramp moved by `seed`, constant chroma.
fn nv12_picture(seed: u8) -> koke_render::reference::YcbcrPicture {
    koke_render::reference::YcbcrPicture::from_fn(
        BUFFER,
        koke_color::ycbcr::CodeDepth::Bits8,
        move |x, y| 16 + (u16::from(seed) + (x * 7 + y * 31) as u16) % 200,
        |_, _| [96, 160],
    )
    .expect("a picture")
}

/// A client dmabuf of `export`, created at once (`create_immed`).
fn client_dmabuf(client: &mut TestClient, export: &ExportedDmabuf, fourcc: Fourcc) -> ClientBuffer {
    let (w, h) = BUFFER;
    let planes = export.planes();
    let spec = DmabufSpec {
        width: w as i32,
        height: h as i32,
        fourcc: fourcc as u32,
        modifier: u64::from(Modifier::Linear),
        planes: planes
            .iter()
            .map(|p| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: p.stride,
            })
            .collect(),
    };
    drop(planes);
    client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf")
}

/// A new NV12 export of `env`'s device, filled.
fn nv12_export(env: &GpuTestEnv, seed: u8) -> ExportedDmabuf {
    export_ycbcr(
        env.device(),
        Fourcc::Nv12,
        Modifier::Linear,
        &nv12_picture(seed),
    )
}

/// A description of PQ on BT.2020, made with `manager`, once it is ready.
fn pq_description(
    s: &mut Session,
    client: &mut TestClient,
    manager: ClientColorManager,
) -> ClientImageDescription {
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a description");
    s.until(client, "the description is ready", |_, c| {
        !c.image_description_events(description).is_empty()
    });
    description
}

/// The session's only capture session, as `kokectl debug capture` shows it.
fn captured(s: &mut Session) -> CaptureSessionInfo {
    let mut sessions = s.app.runtime.state_mut().capture_sessions();
    assert_eq!(sessions.len(), 1, "one capture session");
    sessions.remove(0)
}

/// Iterates until the census counts no pending import check and no fence wait, and no head
/// has a flip pending or work left.
fn until_shown(s: &mut Session, client: &mut TestClient, what: &str) {
    s.until(client, what, |s, _| {
        let census = s.app.runtime.state().census().snapshot();
        census.count(PENDING_DMABUF_IMPORTS) == 0
            && census.count(FENCE_WAITS) == 0
            && s.new_frames_flipped()
    });
}

/// The session of the color windows: [`desk`]'s three heads (HDMI-A-2, DP-2 in HDR10, DP-4)
/// with `args`, any number of losses, and the windows shown.
fn color_session(env: &GpuTestEnv, args: &[&str]) -> (Session, ColorWindows) {
    let mut s = lossy_on(args, desk(), MANY_LOSSES);
    let on = answer(
        &mut s.app,
        Request::OutputHdr {
            output: "DP-2".into(),
            on: true,
            sdr_white: None,
            peak: None,
            min: None,
            save: false,
        },
    );
    assert_eq!(on, Response::Ok(Value::Null));
    s.until_app("DP-2 is in HDR", |s| {
        s.app.heads.get(DP2).is_some_and(|h| !h.hdr.held())
    });
    let mut client = s.connect();
    let manager = client.bind_color_manager(2).expect("a color manager");
    let pq = pq_description(&mut s, &mut client, manager);

    let pq_window = client.create_toplevel().expect("the PQ window");
    s.until(&mut client, "configured", |_, c| c.is_configured(pq_window));
    client
        .ack_configure_and_attach_shm(pq_window, ShmContents::Pattern)
        .expect("the PQ window's buffer");
    let color = client
        .get_color_surface(manager, pq_window)
        .expect("a color object");
    client
        .set_surface_description(color, pq, PERCEPTUAL)
        .expect("a set");
    client.commit(pq_window).expect("the description");

    let mut exports = vec![nv12_export(env, 0)];
    let yuv_window = client.create_toplevel().expect("the NV12 window");
    s.until(&mut client, "configured", |_, c| {
        c.is_configured(yuv_window)
    });
    let nv12 = client_dmabuf(&mut client, &exports[0], Fourcc::Nv12);
    client
        .ack_configure_and_attach_buffer(yuv_window, nv12)
        .expect("the NV12 commit");

    exports.push(export_rgb(
        env.device(),
        Fourcc::Abgr16161616f,
        Modifier::Linear,
        BUFFER,
    ));
    let half_window = client.create_toplevel().expect("the half-float window");
    s.until(&mut client, "configured", |_, c| {
        c.is_configured(half_window)
    });
    let half = client_dmabuf(&mut client, &exports[1], Fourcc::Abgr16161616f);
    client
        .ack_configure_and_attach_buffer(half_window, half)
        .expect("the half-float commit");

    let full = client.create_toplevel().expect("the full-screen window");
    client.set_fullscreen_on(full, "DP-2").expect("full screen");
    s.until(&mut client, "configured full screen", |_, c| {
        c.last_configure(full).is_some_and(|k| k.fullscreen)
    });
    let full_color = client
        .get_color_surface(manager, full)
        .expect("a color object");
    client
        .set_surface_description(full_color, pq, PERCEPTUAL)
        .expect("a set");
    let (width, height) = client.last_configure(full).expect("a configure").size;
    client
        .ack_configure_and_attach_shm(full, ShmContents::White { width, height })
        .expect("the full-screen commit");

    let feedback = client
        .get_color_feedback(manager, pq_window)
        .expect("a feedback");
    let preferred = client.get_preferred(feedback, false).expect("preferred");
    let mut outputs = 0;
    while client.get_color_output(manager, outputs).is_ok() {
        outputs += 1;
    }
    assert_eq!(outputs, 3, "a color object of each output");
    let token = client.sync();
    s.until(&mut client, "the requests are processed", |_, c| {
        c.is_synced(token)
    });
    until_shown(&mut s, &mut client, "the windows are shown");
    s.until(&mut client, "the NV12 buffer is drawn", |s, _| {
        plane_views(s) == 2
    });
    client.take_output_color_log();
    let windows = ColorWindows {
        client,
        pq_window,
        yuv_window,
        shown: [nv12, half],
        exports,
        descriptions: [pq, preferred],
        feedback,
    };
    (s, windows)
}

fn plane_views(s: &Session) -> u64 {
    s.app
        .runtime
        .state()
        .census()
        .snapshot()
        .count(census_keys::IMAGE_PLANE_VIEWS)
}

/// The surfaces of the session's windows, in the order they mapped.
fn window_surfaces(s: &Session) -> Vec<WlSurface> {
    s.app
        .runtime
        .state()
        .windows()
        .iter()
        .map(|(_, record)| {
            record
                .window()
                .toplevel()
                .expect("a Wayland toplevel")
                .wl_surface()
                .clone()
        })
        .collect()
}

impl ColorWindows {
    /// The facts, after a round trip that sees no protocol error.
    fn facts(&mut self, s: &mut Session) -> ColorFacts {
        let token = self.client.sync();
        s.until(&mut self.client, "a round trip", |_, c| c.is_synced(token));
        let plans = window_surfaces(s)
            .iter()
            .map(|surface| {
                surface_color_plan(surface).map(|plan| {
                    (
                        plan.revision.get(),
                        plan.description.as_ref().map(|d| d.wide_identity()),
                    )
                })
            })
            .collect();
        let census = s.app.runtime.state().census().snapshot();
        ColorFacts {
            plans,
            descriptions: self
                .descriptions
                .iter()
                .map(|&d| self.client.image_description_events(d).to_vec())
                .collect(),
            preferred: self.client.preferred_events(self.feedback).to_vec(),
            counted: (
                census.count(COLOR_IMAGE_DESCRIPTIONS),
                census.count(COLOR_SURFACE_PLANS),
            ),
        }
    }

    /// Commits a new NV12 buffer (a new export) to the NV12 window; returns it.
    fn commit_new_nv12(&mut self, env: &GpuTestEnv) -> ClientBuffer {
        let seed = u8::try_from(self.exports.len()).unwrap_or(u8::MAX);
        self.exports.push(nv12_export(env, seed));
        let export = self.exports.last().expect("the export");
        let buffer = client_dmabuf(&mut self.client, export, Fourcc::Nv12);
        self.client
            .attach_buffer(self.yuv_window, buffer)
            .expect("the NV12 commit");
        self.shown[0] = buffer;
        buffer
    }

    /// Requires that the shown dmabufs are created and not released.
    fn assert_shown_kept(&self, what: &str) {
        for buffer in self.shown {
            assert_eq!(
                self.client.buffer_state(buffer),
                Some(BufferState::Created),
                "{what}"
            );
            assert!(
                !self.client.is_dmabuf_released(buffer),
                "{what}: a buffer on the screen is released"
            );
        }
    }
}

/// Full redraws until every head has drawn to each buffer of its chain, which the renderer
/// imports as a render target: then the census counts the chains' buffers whatever frames
/// came before, and the only imports a stage meets are the client buffers'.
fn draw_every_buffer(s: &mut Session, w: &mut ColorWindows, what: &str) {
    for _ in 0..CHAIN_CYCLE {
        s.redraw_in_full();
        until_shown(s, &mut w.client, &format!("{what}: a full redraw flips"));
    }
}

/// The verdicts of a loss whose rebuild is the `n`-th (4.10): the rebuild done, the session
/// going on with one device, the new device's frames flipped on every head without a
/// modeset, the NV12 buffer imported by the new device (its two plane views alone), the shown
/// buffers kept, the colors and what the client was told as before (`facts`), no output
/// description change, and the census at its baseline (taken after the first loss: the
/// census before it counts the imports of the scanout buffers the earlier frames drew to).
fn expect_recovered(
    s: &mut Session,
    w: &mut ColorWindows,
    n: u64,
    facts: &ColorFacts,
    baseline: &mut Option<CensusSnapshot>,
) {
    let what = format!("loss {n}");
    s.until(&mut w.client, &format!("{what}: rebuilt"), |s, _| {
        s.rebuilt(n)
    });
    s.assert_going_on();
    until_shown(s, &mut w.client, &format!("{what}: a new frame flips"));
    for _ in 0..super::super::MAX_ITERATIONS {
        let _ = s.app.settled_census();
        if plane_views(s) == 2 {
            break;
        }
        s.iterate(Some(&mut w.client));
    }
    assert_eq!(
        plane_views(s),
        2,
        "{what}: the new device's import of the NV12 buffer alone: {:?}",
        s.app.runtime.state().census().snapshot()
    );
    draw_every_buffer(s, w, &what);

    assert_eq!(s.devices(), 1, "{what}");
    assert_eq!(s.modesets(), 0, "{what}: KMS keeps the screens");
    w.assert_shown_kept(&what);
    assert_eq!(&w.facts(s), facts, "{what}: the colors");
    assert!(
        w.client.take_output_color_log().is_empty(),
        "{what}: no output description change"
    );
    s.until(&mut w.client, &format!("{what}: at rest"), |s, _| {
        s.held() == 0
            && s.new_frames_flipped()
            && s.app
                .runtime
                .completed()
                .is_ok_and(|done| done >= s.app.runtime.last_submitted())
    });
    let census = s.app.settled_census();
    let baseline = baseline.get_or_insert_with(|| census.clone());
    let diff = baseline.diff(&census);
    assert!(diff.is_empty(), "{what}: the census differs:\n{diff}");
}

/// E2's L3 count: ten losses, half at a submission and half by IPC, with the color windows
/// on the screens.
#[test]
fn ten_losses_with_color_windows_on_the_screens() {
    let env = GpuTestEnv::new("ten_losses_with_color_windows_on_the_screens");
    let (mut s, mut w) = color_session(&env, &[]);
    let facts = w.facts(&mut s);
    assert_eq!(
        facts.plans.iter().filter(|p| p.is_some()).count(),
        3,
        "the PQ, NV12 and full-screen windows have plans, the untagged half floats none: \
         {facts:?}"
    );
    let mut baseline = None;

    for n in 1..=LOSSES {
        if n % 2 == 0 {
            s.lose_by_ipc();
        } else {
            s.lose_at_next_submission();
        }
        expect_recovered(&mut s, &mut w, n, &facts, &mut baseline);
    }

    assert_eq!(s.epoch().get(), LOSSES);
    drop(w.client);
    s.end();
    drop(w.exports);
    env.finish();
}

/// E2's failure stages of 4.10 that the session goes on through, once each, with the color
/// windows on the screens.
#[test]
fn a_loss_at_each_failure_stage_with_color_windows_on_the_screens() {
    let env = GpuTestEnv::new("a_loss_at_each_failure_stage_with_color_windows_on_the_screens");
    let (mut s, mut w) = color_session(&env, &[]);
    draw_every_buffer(&mut s, &mut w, "before the stages");
    let mut facts = w.facts(&mut s);
    let mut baseline = None;
    let mut n = 0;

    // A YCbCr import (the import check of a new buffer of the NV12 window), at each stage.
    for stage in [
        LossStage::ImportMemory,
        LossStage::ImportPlaneView(0),
        LossStage::ImportPlaneView(1),
    ] {
        n += 1;
        inject_loss_at(s.app.runtime.renderer_mut().gpu(), stage);
        let replaced = w.shown[0];
        w.commit_new_nv12(&env);
        expect_recovered_new_plan(&mut s, &mut w, n, &mut facts, &mut baseline, replaced);
    }

    // A refused submission, and the implicit fences of a frame.
    n += 1;
    s.lose_at_next_submission();
    expect_recovered(&mut s, &mut w, n, &facts, &mut baseline);
    for stage in [LossStage::FenceWait, LossStage::FenceAttach] {
        n += 1;
        inject_loss_at(s.app.runtime.renderer_mut().gpu(), stage);
        s.redraw_in_full();
        expect_recovered(&mut s, &mut w, n, &facts, &mut baseline);
    }

    // A capture of DP-2 on the tone-mapped path (a PQ window is shown there): once the
    // server holds the frame (before the iteration's end draws it), the submission that
    // carries its tone map (DP-2's full redraw) is refused. Drawn on no device, the frame
    // rides the new device's frame (ADR-010 decision 14) and is drawn there once, tone
    // mapped.
    n += 1;
    let mut grim = s.connect();
    let session = grim
        .capture_output("DP-2", false)
        .expect("a capture session");
    s.until(&mut grim, "the session is told its buffers", |_, c| {
        c.capture_constraints(session).is_some_and(|k| k.dones > 0)
    });
    let (width, height) = grim
        .capture_constraints(session)
        .and_then(|k| k.size)
        .expect("a buffer size");
    let (width, height) = (width as i32, height as i32);
    until_shown(&mut s, &mut grim, "the heads are at rest");
    let frame = grim.capture_frame(session, width, height).expect("a frame");
    s.dispatch_until(&mut grim, "the server holds the frame", |s| {
        captured(s).waiting == 1
    });
    assert_eq!(captured(&mut s).hdr_tonemapped, 0, "nothing drawn yet");
    // The other heads hold their frames, so that the first submission is DP-2's.
    let others: Vec<HeadId> = s
        .app
        .heads
        .ids()
        .into_iter()
        .filter(|&head| head != DP2)
        .collect();
    for &head in &others {
        s.hold_head(head, true);
    }
    let (epoch, submitted) = (s.epoch(), s.app.runtime.last_submitted());
    inject_loss_at_submission(s.app.runtime.renderer_mut().gpu(), 1);
    s.redraw_head_in_full(DP2);
    // The iteration's end draws, and the next one's start rebuilds.
    s.until(&mut grim, "DP-2's frame is refused", |s, _| {
        !loss_armed(s.app.runtime.renderer_mut().gpu())
    });
    // DP-2's frame carries the session's first frame (ADR-010 decision 2), drawn by no
    // submission of the lost device.
    assert_eq!(
        (s.epoch(), s.app.runtime.last_submitted()),
        (epoch, submitted),
        "no submission came before the refused one"
    );
    let failures: Vec<(HeadId, u32)> = s
        .app
        .heads
        .ids()
        .into_iter()
        .map(|head| {
            let h = s.app.heads.get(head).expect("a head");
            (head, h.clock.consecutive_failures())
        })
        .collect();
    assert!(
        failures
            .iter()
            .all(|&(head, count)| count == u32::from(head == DP2)),
        "DP-2's frame was refused, no other head drew: {failures:?}"
    );
    for &head in &others {
        s.hold_head(head, false);
    }
    s.until(&mut grim, "the device is rebuilt", |s, _| s.rebuilt(n));
    s.until(&mut grim, "the frame ends", |_, c| {
        c.capture_frame_state(frame) != Some(CaptureFrameState::Pending)
    });
    assert_eq!(
        (
            grim.capture_frame_state(frame),
            grim.capture_frame_outcomes(frame)
        ),
        (Some(CaptureFrameState::Ready), 1),
        "drawn on no device, the frame rides the new device's"
    );
    assert_eq!(
        captured(&mut s).hdr_tonemapped,
        1,
        "drawn once, tone mapped, by the new device"
    );
    grim.destroy_capture_frame(frame);
    s.until(&mut grim, "a frame of the new device flips", |s, _| {
        s.new_frames_flipped()
    });
    let again = grim.capture_frame(session, width, height).expect("a frame");
    s.until(&mut grim, "a capture of the new device", |_, c| {
        c.capture_frame_state(again) != Some(CaptureFrameState::Pending)
    });
    assert_eq!(
        grim.capture_frame_state(again),
        Some(CaptureFrameState::Ready)
    );
    assert_eq!(captured(&mut s).hdr_tonemapped, 2, "the tone-mapped path");
    grim.destroy_capture_frame(again);
    grim.destroy_capture(session);
    let token = grim.sync();
    s.until(&mut grim, "the capture is gone", |_, c| c.is_synced(token));
    drop(grim);
    // While the session lived, the capture indicator's badge composited every head (m6-plan
    // 4.12), and the new device imported their swapchains' buffers that scanning out had
    // spared: the census's baseline is taken again here.
    baseline = None;
    expect_recovered(&mut s, &mut w, n, &facts, &mut baseline);

    // The middle of DP-2's switch to SDR: its description changes once, when the switch is
    // presented, however the loss falls.
    n += 1;
    let off = answer(
        &mut s.app,
        Request::OutputHdr {
            output: "DP-2".into(),
            on: false,
            sdr_white: None,
            peak: None,
            min: None,
            save: false,
        },
    );
    assert_eq!(off, Response::Ok(Value::Null));
    s.until(&mut w.client, "the switch holds DP-2", |s, _| {
        s.app.heads.get(DP2).is_some_and(|h| h.hdr.held())
    });
    s.lose_by_ipc();
    s.until(&mut w.client, "the device is rebuilt", |s, _| s.rebuilt(n));
    s.until(&mut w.client, "the switch is over", |s, _| {
        s.app.heads.get(DP2).is_some_and(|h| !h.hdr.held())
    });
    s.redraw_in_full();
    until_shown(&mut s, &mut w.client, "a frame of the new device flips");
    let changed: Vec<OutputColorEvent> = w
        .client
        .take_output_color_log()
        .into_iter()
        .filter(|e| matches!(e, OutputColorEvent::Changed(_)))
        .collect();
    assert_eq!(
        changed.len(),
        1,
        "DP-2's description changed once: {changed:?}"
    );
    let switched = w.facts(&mut s);
    assert_eq!(switched.plans, facts.plans, "the plans are the surfaces'");
    assert_eq!(switched.descriptions, facts.descriptions);
    facts = switched;
    baseline = None;
    expect_recovered(&mut s, &mut w, n, &facts, &mut baseline);

    // A pause of the session: rebuilt while paused, redrawn at the resume (its modeset).
    n += 1;
    s.pause();
    s.lose_by_ipc();
    s.until(&mut w.client, "the device is rebuilt", |s, _| s.rebuilt(n));
    let modesets = s.modesets();
    s.activate();
    until_shown(&mut s, &mut w.client, "the resume's frames flip");
    assert!(s.modesets() > modesets, "the resume's own modesets");
    s.journal.take();
    expect_recovered(&mut s, &mut w, n, &facts, &mut baseline);

    // A hotplug that settles: DP-4 goes, then the loss; the others are rebuilt.
    n += 1;
    s.app.kms.set_connected(DP4.0, false);
    s.udev.connectors_changed();
    s.lose_by_ipc();
    s.until(&mut w.client, "DP-4 is let go", |s, _| {
        s.app.heads.get(DP4).is_none()
    });
    s.redraw_in_full();
    baseline = None;
    w.client.take_output_color_log();
    expect_recovered(&mut s, &mut w, n, &facts, &mut baseline);

    // A driver loss the kernel retired is rebuilt by default too (J-12539; another test);
    // with the injected loss's outcome `idle` every loss above was.
    drop(w.client);
    s.end();
    drop(w.exports);
    env.finish();
}

/// [`expect_recovered`] for a loss in the import check of `w`'s new NV12 buffer, which
/// replaced `replaced`: the creation is not refused (no `failed`, no protocol error) and is
/// answered once the next device has checked it; the new buffer is the window's (its plan's
/// revision moves on with its new buffer, nothing else does).
fn expect_recovered_new_plan(
    s: &mut Session,
    w: &mut ColorWindows,
    n: u64,
    facts: &mut ColorFacts,
    baseline: &mut Option<CensusSnapshot>,
    replaced: ClientBuffer,
) {
    s.until(&mut w.client, "the device is rebuilt", |s, _| s.rebuilt(n));
    s.assert_going_on();
    until_shown(s, &mut w.client, "the new buffer is shown");
    s.until(&mut w.client, "the replaced buffer is released", |_, c| {
        c.is_dmabuf_released(replaced)
    });
    w.client
        .destroy_dmabuf(replaced)
        .expect("the replaced buffer goes");
    let now = w.facts(s);
    assert_eq!(now.descriptions, facts.descriptions, "loss {n}");
    assert_eq!(now.preferred, facts.preferred, "loss {n}");
    assert_eq!(now.counted, facts.counted, "loss {n}");
    *facts = now;
    expect_recovered(s, w, n, facts, baseline);
}

/// E2 (4.10's quiesce outcomes): a loss the driver reported and the kernel retired is
/// rebuilt with `--debug-rebuild-real-loss` (`outcome=lost-retired`), with the colors kept.
#[test]
fn a_retired_driver_loss_with_color_windows_is_rebuilt() {
    let env = GpuTestEnv::new("a_retired_driver_loss_with_color_windows_is_rebuilt");
    let (mut s, mut w) = color_session(&env, &["--debug-rebuild-real-loss"]);
    let facts = w.facts(&mut s);

    let ((), log) = capture(|| {
        simulate_idle_wait(
            s.app.runtime.renderer_mut().gpu(),
            SimulatedIdleWait::DeviceLost,
        );
        s.lose_by_ipc();
        expect_recovered(&mut s, &mut w, 1, &facts, &mut None);
    });

    assert_eq!(
        one_line(&log, "gpu recovered").field("outcome"),
        Some("lost-retired")
    );
    drop(w.client);
    s.end();
    drop(w.exports);
    env.finish();
}

/// E2 (4.10's quiesce outcomes): a driver loss whose latest submission the kernel did not
/// finish ends the session (exit 1) and releases nothing: the shown buffers stay the
/// client's, no hold of a frame of the lost device is dropped.
#[test]
fn an_unproven_driver_loss_with_color_windows_releases_nothing() {
    let env = GpuTestEnv::new("an_unproven_driver_loss_with_color_windows_releases_nothing");
    let (mut s, mut w) = color_session(&env, &["--debug-gpu-delay", "40"]);
    w.client
        .attach_shm(w.pq_window, ShmContents::Pattern)
        .expect("a buffer commit");
    s.until(
        &mut w.client,
        "a frame holds the PQ window's buffer",
        |s, _| s.held() > 0,
    );
    let (never, _writer): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");

    let ((), log) = capture(|| {
        let gpu = s.app.runtime.renderer_mut().gpu();
        simulate_idle_wait(gpu, SimulatedIdleWait::DeviceLost);
        replace_latest_fence(gpu, SyncFile::from_fd(never));
        s.lose_by_ipc();
        s.iterate(Some(&mut w.client));
    });

    assert!(s.app.stop.is_stopping());
    assert!(
        one_line(&log, "gpu recovery failed")
            .field("error")
            .is_some_and(|e| e.contains("did not confirm the end of its work")),
        "{log:?}"
    );
    assert!(s.held() > 0, "the frame's hold is kept");
    w.assert_shown_kept("an unproven loss");
    drop(w.client);
    let error = s
        .exit(false, ValidationMode::On)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
    drop(w.exports);
    env.finish();
}

/// E2 (4.10's start-up check row: a loss in the next device's check is told apart from
/// `FormatsChanged`): a loss at the next device's check (at its first submission, at a
/// YCbCr pair's import) fails the opening of that device with the loss; the rebuild gives
/// up (exit 1) as one that cannot open its device, not as `FormatsChanged`, and the old
/// renderer stays with one device.
#[test]
fn a_loss_in_the_next_devices_check_is_no_change_of_formats() {
    let env = GpuTestEnv::new("a_loss_in_the_next_devices_check_is_no_change_of_formats");
    for fault in [
        CheckFault::LoseAtFirstSubmission,
        CheckFault::LoseAtYcbcrImport,
    ] {
        let (mut s, w) = color_session(&env, &[]);
        fault_next_check(fault);

        let ((), log) = capture(|| {
            s.lose_by_ipc();
            s.until_stopped();
        });

        let failed = one_line(&log, "gpu recovery failed");
        assert_eq!(failed.level, Level::ERROR);
        let error = failed.field("error").unwrap_or_default();
        assert!(
            error.contains("cannot open the next GPU device"),
            "{fault:?}: {failed:?}"
        );
        assert!(!error.contains("formats differ"), "{fault:?}: {failed:?}");
        assert_eq!(s.devices(), 1, "{fault:?}: the new device is gone");
        assert_eq!(s.epoch(), koke_gpu::DeviceEpoch::FIRST, "{fault:?}");
        drop(w.client);
        let status = s.exit(false, ValidationMode::Fatal);
        assert_eq!(status.expect_err("the session failed").exit_code(), 1);
        drop(w.exports);
    }
    env.finish();
}

/// E2 (4.10's start-up check row, 3 の 33): a next device whose start-up check refuses the
/// YCbCr pairs the session advertises gives up the rebuild with `FormatsChanged` (exit 1),
/// before anything is replaced.
#[test]
fn a_next_device_that_refuses_the_ycbcr_pairs_changes_the_formats() {
    let env = GpuTestEnv::new("a_next_device_that_refuses_the_ycbcr_pairs_changes_the_formats");
    let (mut s, w) = color_session(&env, &[]);
    fault_next_check(CheckFault::RefuseYcbcr);

    let ((), log) = capture(|| {
        s.lose_by_ipc();
        s.until_stopped();
    });

    let failed = one_line(&log, "gpu recovery failed");
    assert!(
        failed
            .field("error")
            .is_some_and(|e| e.contains("formats differ")),
        "{failed:?}"
    );
    assert_eq!(s.devices(), 1, "the new device is gone");
    assert_eq!(s.epoch(), koke_gpu::DeviceEpoch::FIRST);
    drop(w.client);
    let status = s.exit(false, ValidationMode::Fatal);
    assert_eq!(status.expect_err("the session failed").exit_code(), 1);
    drop(w.exports);
    env.finish();
}
