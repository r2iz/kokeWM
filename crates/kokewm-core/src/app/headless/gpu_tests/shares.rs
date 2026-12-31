// SPDX-License-Identifier: GPL-3.0-or-later
//! A window share of a decorated window's frame on the GPU (judgment-log 144.3; `[capture]
//! window_decoration = "frame"`, the default): an ext-image-copy toplevel capture of a window
//! kokeWM decorates (no host: the emergency frame, 28 above and 3 on the other sides, filled
//! `#222222AA` focused, `#333333DD` not) streams the frame, the client at the band's inset,
//! from the share's decorated layer; hidden, it still does; it is told only what changed
//! (verify-feasibility's A-2), an overview's card of the window drawn between its frames too
//! (the card's decorated layer is not the share's); a window whose surfaces need color
//! adaptation is shared undressed at the same size, transparent where no surface lies. What
//! the screen shows of a decoration and the share leaves out (read back by an independent
//! device): its shadows, inside the frame as outside it; the corners a rounded frame leaves
//! (transparent); users' shader fills (the decoration's own fill under them shows).

use std::num::NonZeroU32;

use koke_geom::{Point, Rect, Scale120};
use koke_gpu::testing::GpuTestEnv;
use koke_gpu::{DeviceEpoch, DeviceOptions, GpuDevice, Validation};
use koke_policy::contract::ui::UiFill;
use koke_policy::contract::{Command, DeclareShader, ShaderKind as WireKind};
use koke_render::reference::Image8;
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use koke_ui::{Color, Fill, Shadow, Style};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::losses::{Untimed, first_output, groups_on_a_row};
use super::shader_losses::{
    BACKDROP, BAR, Checks, FILL, FILLED, Helper, declaration, filled_decoration, key_of,
    map_decorated,
};
use super::{MAX_ITERATIONS, Session, WINDOW, capture_first_toplevel, finish_capture, only_window};
use crate::app::cli::ValidationMode;
use crate::app::overview::Phase;
use crate::app::overview::open::Opening;
use crate::app::policy::bridge::Effect;
use crate::app::shaders::declared::DeclaredShaders;
use crate::app::ui::paint::decorations::UiShows;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::window_layers::bent::testing::{framed_casting, framed_looking};
use crate::testkit::client::{
    CaptureFrameState, ClientCapture, ClientToplevel, DecorationMode, ParamsRequest, ShmContents,
    TestClient,
};
use crate::testkit::log_capture::capture as logged_by;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The emergency frame around [`WINDOW`] on the first output (scale 1): 3 + 64 + 3 by
/// 28 + 48 + 3.
pub(super) const FRAME: (i32, i32) = (70, 79);
/// Where the client lies in the frame's capture: the band's left and top.
pub(super) const INSET: (i32, i32) = (3, 28);
/// What a share that shows its window undressed logs once.
const UNDRESSED: &str = "a decorated window's share shows it without its decoration";
/// The decorations' colors of the tests that look at the screen too (RGBA8), opaque.
pub(super) const RED: Color = Color(0xFF00_00FF);
pub(super) const GREEN: Color = Color(0x00FF_00FF);
pub(super) const BLUE: Color = Color(0x0000_FFFF);
/// [`RED`] and [`BLUE`] as a capture's ARGB8888 pixels ([`pixel`]'s `[b, g, r, a]`).
const RED_PIXEL: [u8; 4] = [0, 0, 255, 255];
const BLUE_PIXEL: [u8; 4] = [255, 0, 0, 255];
/// Where those tests rest a window's frame: its corner on the first output (scale 1), room
/// for the shadows around it.
pub(super) const AT: (f64, f64) = (100.0, 60.0);

/// Maps a white [`WINDOW`] toplevel that kokeWM decorates (server-side) and waits until the
/// outputs show it and settle, with its frame's texts measured: their first measure (the fonts
/// load on the text worker's thread) lays the frame out again, over a decoration a test put
/// there before, and is damage of its own.
pub(super) fn map_decorated_window(s: &mut Session, client: &mut TestClient) -> ClientToplevel {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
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
    client.request_frame(toplevel).expect("a frame request");
    s.until(client, "the window's frame callback is done", |_, c| {
        c.frames_done(toplevel) >= 1
    });
    s.until(client, "the frame's texts are measured", |s, _| {
        s.app.runtime.state().ui_paint.texts_measured()
    });
    s.until(client, "the outputs settle", |s, _| s.settled());
    toplevel
}

/// Rectangles told as damage: `(x, y, width, height)`.
type Told = Vec<(i32, i32, i32, i32)>;

/// A frame of `capture` (the frame's size, [`FRAME`]), drawn: its ARGB8888 pixels and the
/// damage told.
fn frame_of(s: &mut Session, client: &mut TestClient, capture: ClientCapture) -> (Vec<u8>, Told) {
    frame_sized(s, client, capture, FRAME)
}

/// A frame of `capture` of `(width, height)`, drawn: its ARGB8888 pixels and the damage told.
pub(super) fn frame_sized(
    s: &mut Session,
    client: &mut TestClient,
    capture: ClientCapture,
    (width, height): (i32, i32),
) -> (Vec<u8>, Told) {
    let frame = client
        .capture_frame(capture, width, height)
        .expect("a frame");
    assert_eq!(finish_capture(s, client, frame), CaptureFrameState::Ready);
    let pixels = client.capture_frame_pixels(frame).expect("the buffer");
    let damage = client
        .capture_frame_told(frame)
        .expect("told")
        .damage
        .clone();
    client.destroy_capture_frame(frame);
    (pixels[..(width * height * 4) as usize].to_vec(), damage)
}

/// The ARGB8888 pixel `(x, y)` of a frame's capture, as `[b, g, r, a]`.
fn pixel(pixels: &[u8], at: (i32, i32)) -> [u8; 4] {
    pixel_of(pixels, FRAME.0, at)
}

/// The ARGB8888 pixel `(x, y)` of a capture `width` pixels wide, as `[b, g, r, a]` (and a
/// window shot's RGBA pixel, as `[r, g, b, a]`: `shots`).
pub(super) fn pixel_of(pixels: &[u8], width: i32, (x, y): (i32, i32)) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

/// Window `id`'s frame rests at [`AT`] and its draw path shows `revision` (published as the UI
/// drive would); the outputs settle.
///
/// Whenever the text worker measured its title anew (its fonts loaded late, say), kokeWM lays
/// its own frame of the window out again and shows it instead: `revision` is published until it
/// stays, with nothing left to measure.
pub(super) fn dress(
    s: &mut Session,
    client: &mut TestClient,
    id: WindowId,
    revision: UiSceneRevision,
) {
    let state = s.app.runtime.state_mut();
    let size = state.windows().rect(id).expect("its frame").size();
    let frame = Rect::new(Point::new(AT.0, AT.1), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    for _ in 0..MAX_ITERATIONS {
        let state = s.app.runtime.state_mut();
        let shows = UiShows::Decoration(revision.clone());
        state.ui_paint.published(id, Some(shows));
        state.redraw_moved();
        s.until(client, "the outputs show the new look", |s, _| {
            let state = s.app.runtime.state();
            let texts = state.ui_paint.service().accounts();
            texts.is_none_or(|texts| texts.requests.count == 0)
                && !state.redraw_pending()
                && s.settled()
        });
        let shown = s.app.runtime.state().ui_paint.shown_revision(id);
        if shown.is_some_and(|shown| shown.id() == revision.id()) {
            return;
        }
    }
    panic!("the look does not stay");
}

/// What the first output shows at `(x, y)` of a frame resting at [`AT`] (scale 1), as
/// `[r, g, b, a]`.
fn on_screen(screen: &Image8, (x, y): (i32, i32)) -> [u8; 4] {
    let at = |rest: f64, d: i32| u32::try_from(rest as i32 + d).expect("on the output");
    screen.rgba(at(AT.0, x), at(AT.1, y))
}

/// Whether a pixel of 8 bits a channel is `want`'s within the rounding of the layer's
/// half floats.
pub(super) fn near(got: [u8; 4], want: [u8; 4]) -> bool {
    got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2)
}

/// An opaque [`GREEN`] shadow of a box, grown by `spread` around it, its edge hard.
pub(super) fn green_shadow(spread: f32) -> Shadow {
    Shadow {
        color: GREEN,
        radius: 0.0,
        offset_x: 0.0,
        offset_y: 0.0,
        spread,
        blend: None,
    }
}

/// Whether every pixel of the client's place in a frame's capture is opaque white.
fn client_white(pixels: &[u8]) -> bool {
    let (w, h) = WINDOW;
    (0..h).all(|y| (0..w).all(|x| pixel(pixels, (INSET.0 + x, INSET.1 + y)) == [255; 4]))
}

/// Judgment-log 144.3: a toplevel capture of a window kokeWM decorates streams its frame: the
/// buffers are the frame's size, the client lies at the band's inset, and the band shows the
/// decoration's fill (translucent: its alpha), from the share's own decorated layer (no card
/// or bent window shares it); the told transform is normal.
#[test]
fn a_decorated_windows_share_shows_its_title_bar_on_top_and_its_client_at_the_inset() {
    let env = GpuTestEnv::new(
        "a_decorated_windows_share_shows_its_title_bar_on_top_and_its_client_at_the_inset",
    );
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (width, height) = FRAME;
    assert_eq!(
        client
            .capture_constraints(capture)
            .expect("constraints")
            .size,
        Some((width as u32, height as u32))
    );
    let (pixels, damage) = frame_of(&mut s, &mut client, capture);
    assert_eq!(damage, [(0, 0, width, height)]);
    assert!(client_white(&pixels), "the client at the inset");
    for at in [
        (1, 1),
        (width / 2, 2),
        (1, height / 2),
        (width - 2, height - 2),
    ] {
        let [_, _, _, a] = pixel(&pixels, at);
        assert!(
            (150..=240).contains(&a),
            "{at:?}: the frame's fill, alpha {a}"
        );
    }
    let window = only_window(&s);
    let shown = (s.app.runtime.state().windows().get(window))
        .expect("the window")
        .window()
        .clone();
    assert!(
        s.app.runtime.holds_shared_layer(&shown, Scale120::ONE),
        "the share's decorated layer"
    );
    drop((shown, client));
    s.end();
    env.finish();
}

/// Verify-feasibility's A-2 (ADR-010's G6 addendum 2 for a dressed share): a share of a
/// window's frame is told only what changed: a commit that changes the client's corner is told
/// as that corner moved into the frame's space (by the band's inset), shown or hidden on
/// another workspace (the first frame after the hiding takes the decoration's unfocused
/// look); the band keeps the decoration while hidden.
#[test]
fn a_dressed_share_is_told_only_what_changed() {
    let env = GpuTestEnv::new("a_dressed_share_is_told_only_what_changed");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = map_decorated_window(&mut s, &mut client);
    let capture = capture_first_toplevel(&mut s, &mut client);
    frame_of(&mut s, &mut client, capture);

    client
        .rewrite(toplevel, [0, 0, 8, 8])
        .expect("the corner's commit");
    let (pixels, damage) = frame_of(&mut s, &mut client, capture);
    assert_eq!(damage, [(INSET.0, INSET.1, 8, 8)], "only what changed");
    assert!(!client_white(&pixels), "the corner changed");

    let window = only_window(&s);
    s.app
        .runtime
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetHidden(window, true)));
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let (pixels, _) = frame_of(&mut s, &mut client, capture);
    let [_, _, _, a] = pixel(&pixels, (1, 1));
    assert!(a > 0, "hidden, the band keeps the decoration");
    // Black over the whole buffer, its 8 × 8 at (8, 8) damaged (Codex's review of S4: a
    // second `rewrite` would turn the bytes white again where the GPU already has white).
    client
        .fill(toplevel, [0, 0, 0, 255], [8, 8, 8, 8])
        .expect("the next commit");
    let (pixels, damage) = frame_of(&mut s, &mut client, capture);
    assert_eq!(
        damage,
        [(INSET.0 + 8, INSET.1 + 8, 8, 8)],
        "hidden, only what changed"
    );
    assert_eq!(
        pixel(&pixels, (INSET.0 + 10, INSET.1 + 10)),
        [0, 0, 0, 255],
        "the damaged square is black"
    );
    drop(client);
    s.end();
    env.finish();
}

/// Judgment-log 144.3 (the dressing rule, J-10764's): a decorated window whose surfaces need
/// color adaptation (PQ) is shared undressed at the frame's size: the client at the inset, the
/// band transparent where no surface lies; told once (DEBUG) why.
#[test]
fn an_undressed_decorated_windows_share_is_its_frame_with_transparent_insets() {
    let env = GpuTestEnv::new(
        "an_undressed_decorated_windows_share_is_its_frame_with_transparent_insets",
    );
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = map_decorated_window(&mut s, &mut client);
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let pq = client.create_from_params(creator).expect("a create");
    s.iterate(Some(&mut client));
    client
        .set_image_description(manager, toplevel, pq)
        .expect("tagged");
    client.commit(toplevel).expect("the description");
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (width, height) = FRAME;
    assert_eq!(
        client
            .capture_constraints(capture)
            .expect("constraints")
            .size,
        Some((width as u32, height as u32)),
        "the frame's size, undressed too"
    );
    let ((pixels, _), logged) = logged_by(|| frame_of(&mut s, &mut client, capture));
    for at in [(1, 1), (width / 2, 2), (1, height / 2)] {
        assert_eq!(pixel(&pixels, at)[3], 0, "{at:?}: transparent");
    }
    assert!(
        pixel(&pixels, (INSET.0 + 10, INSET.1 + 10))[3] > 0,
        "the client at the inset"
    );
    let told = logged.lines(UNDRESSED);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0].field("reason"),
        Some("its surfaces need color adaptation")
    );
    drop(client);
    s.end();
    env.finish();
}

/// Judgment-log 144.3 (J-11546; the plan's "shadows cut"): a share cuts every shadow of the
/// decoration, inside its frame as outside it. The red frame casts a green shadow past its
/// edges, and its blue bar one over the bands beside and below it: the screen shows the green
/// there, the share the frame's red and the bar's blue, nothing green. (The frame's own shadow
/// lies past the frame, which the crop cuts too; a rounded frame's lies inside the frame's
/// corners: [`a_rounded_frames_share_is_transparent_outside_its_corner`].)
#[test]
fn a_decorated_windows_share_cuts_its_shadow() {
    let env = GpuTestEnv::new("a_decorated_windows_share_cuts_its_shadow");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let window = only_window(&s);
    let bar = Style {
        fill: Some(Fill::Solid(BLUE)),
        shadows: Some(vec![green_shadow(INSET.0 as f32)]),
        ..Style::default()
    };
    let (w, h) = WINDOW;
    let revision = framed_casting(
        (w as u32, h as u32),
        RED,
        Some(bar),
        vec![green_shadow(8.0)],
    );
    dress(&mut s, &mut client, window, revision);
    let screen = s.screen(0, &second);
    let (width, height) = FRAME;
    for at in [(1, 10), (width - 2, 10), (1, INSET.1 + 1), (-4, height / 2)] {
        let [r, g, b, _] = on_screen(&screen, at);
        assert!(
            g > 200 && r < 50 && b < 50,
            "{at:?} on the screen: the shadow's green, not [{r}, {g}, {b}]"
        );
    }

    let capture = capture_first_toplevel(&mut s, &mut client);
    let (pixels, _) = frame_of(&mut s, &mut client, capture);
    assert!(client_white(&pixels), "the client at the inset");
    let (cw, ch) = WINDOW;
    for y in 0..height {
        for x in 0..width {
            let client =
                (INSET.0..INSET.0 + cw).contains(&x) && (INSET.1..INSET.1 + ch).contains(&y);
            let [_, green, _, _] = pixel(&pixels, (x, y));
            assert!(
                client || green <= 2,
                "({x}, {y}): green {green}, of a shadow"
            );
        }
    }
    for (at, want) in [
        ((1, 10), RED_PIXEL),
        ((width - 2, 10), RED_PIXEL),
        ((1, INSET.1 + 1), RED_PIXEL),
        ((width / 2, height - 2), RED_PIXEL),
        ((width / 2, INSET.1 / 2), BLUE_PIXEL),
    ] {
        let got = pixel(&pixels, at);
        assert!(near(got, want), "{at:?}: {got:?}, not {want:?}");
    }
    let shown = (s.app.runtime.state().windows().get(window))
        .expect("the window")
        .window()
        .clone();
    assert!(
        s.app.runtime.holds_shared_layer(&shown, Scale120::ONE),
        "dressed, from the share's decorated layer"
    );
    drop((shown, client));
    s.end();
    drop(second);
    env.finish();
}

/// Judgment-log 144.3 (J-11546; Codex F5 of the plan review): a rounded frame's share is
/// transparent outside its corners (an ARGB8888 buffer: alpha 0), where the screen shows the
/// frame's bright shadow; inside, the frame's red.
#[test]
fn a_rounded_frames_share_is_transparent_outside_its_corner() {
    let env = GpuTestEnv::new("a_rounded_frames_share_is_transparent_outside_its_corner");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let window = only_window(&s);
    let look = Style {
        fill: Some(Fill::Solid(RED)),
        corner_radius: Some(12.0),
        shadows: Some(vec![green_shadow(12.0)]),
        ..Style::default()
    };
    let (w, h) = WINDOW;
    dress(
        &mut s,
        &mut client,
        window,
        framed_looking((w as u32, h as u32), look, None),
    );
    let (width, height) = FRAME;
    let corners = [
        (0, 0),
        (width - 1, 0),
        (0, height - 1),
        (width - 1, height - 1),
    ];
    let screen = s.screen(0, &second);
    for at in corners {
        let [r, g, b, _] = on_screen(&screen, at);
        assert!(
            g > 200 && r < 50 && b < 50,
            "{at:?} on the screen: the shadow's green, not [{r}, {g}, {b}]"
        );
    }

    let capture = capture_first_toplevel(&mut s, &mut client);
    let (pixels, _) = frame_of(&mut s, &mut client, capture);
    for at in corners {
        assert_eq!(
            pixel(&pixels, at),
            [0; 4],
            "{at:?}: outside the corner, transparent"
        );
    }
    for at in [(width / 2, 1), (1, height / 2), (width / 2, height - 2)] {
        let got = pixel(&pixels, at);
        assert!(near(got, RED_PIXEL), "{at:?}: the frame's red, not {got:?}");
    }
    let bottom = INSET.1 + h - 1;
    for x in [INSET.0 + 1, INSET.0 + w - 2] {
        let at = (x, bottom);
        assert!(
            near(pixel(&pixels, at), RED_PIXEL),
            "the frame shows in the client cutout"
        );
        assert!(
            near(on_screen(&screen, at), [255, 0, 0, 255]),
            "the screen has the same cutout"
        );
    }
    assert_eq!(pixel(&pixels, (width / 2, bottom)), [255; 4]);
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

#[test]
fn a_refused_rounded_share_crops_the_client_and_preserves_its_popup() {
    use crate::testkit::client::{PopupParent, PopupSpec};
    use crate::vk_smithay::VkSmithayError;
    let env = GpuTestEnv::new("a_refused_rounded_share_crops_the_client_and_preserves_its_popup");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let top = map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    let (w, h) = WINDOW;
    let look = Style {
        fill: Some(Fill::Solid(RED)),
        corner_radius: Some(12.0),
        ..Style::default()
    };
    s.app
        .runtime
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetHidden(id, true)));
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    let child = client.create_subsurface(top, (w - 1, 4)).unwrap();
    client
        .attach_subsurface_shm(
            child,
            ShmContents::White {
                width: 10,
                height: 10,
            },
        )
        .unwrap();
    client.set_window_geometry(top, [0, 0, w, h]).unwrap();
    client.commit(top).unwrap();
    let popup = client
        .create_popup(
            PopupParent::Toplevel(top),
            PopupSpec::at((w - 4, h - 4), (8, 8)),
        )
        .unwrap();
    client.commit_popup(popup).unwrap();
    s.until(&mut client, "popup configured", |_, c| {
        c.is_popup_configured(popup)
    });
    client
        .ack_popup_and_attach(
            popup,
            ShmContents::White {
                width: 8,
                height: 8,
            },
        )
        .unwrap();
    s.until(&mut client, "the surfaces commit", |s, _| s.settled());
    let state = s.app.runtime.state_mut();
    state.ui_paint.published(
        id,
        Some(UiShows::Decoration(framed_looking(
            (w as u32, h as u32),
            look,
            None,
        ))),
    );
    assert_ne!(
        state.share_client_radii(id, koke_geom::Scale120::ONE),
        crate::elements::effect::Radii::SQUARE
    );

    let vk = s.app.runtime.renderer_mut();
    vk.set_offscreen_budget(0);
    let Err(VkSmithayError::Render(koke_render::RenderError::OverBudget { needed, .. })) =
        vk.create_offscreen(koke_render::OffscreenKind::Layer, (w + 4, h + 4).into())
    else {
        panic!("the budget refuses the probe");
    };
    vk.set_offscreen_budget(needed);

    let capture = capture_first_toplevel(&mut s, &mut client);
    let (pixels, _) = frame_of(&mut s, &mut client, capture);
    assert_eq!(
        pixel(&pixels, (FRAME.0 / 2, 1)),
        [0; 4],
        "the budget refused the frame's layer"
    );
    assert_eq!(
        pixel(&pixels, (INSET.0 + w + 1, INSET.1 + 6)),
        [0; 4],
        "the child cannot spill"
    );
    assert_eq!(
        pixel(&pixels, (INSET.0 + w + 1, INSET.1 + h + 1)),
        [255; 4],
        "the popup is separate"
    );
    drop(client);
    s.end();
    env.finish();
}

/// Judgment-log 144.3 (J-11545; verify-feasibility's A-4, Codex F3 of the plan review): a
/// share draws no user's shader fill. The policy's decoration (as a host declares it) fills its
/// bar's two nodes with users' UI fills over its own red: a cached one (`p[0]`, a sky blue) and
/// one that reads the backdrop (`ui_fill.frag`: the red under it, its channels swapped, blue).
/// The screen shows what the shaders drew; the share the red under them, all over the bar (its
/// pieces hold no fill's texture). A white window behind it makes the decorated one the
/// toplevel list's second.
#[test]
fn a_shader_filled_decoration_never_shows_its_textures_in_a_share() {
    let env = GpuTestEnv::new("a_shader_filled_decoration_never_shows_its_textures_in_a_share");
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
    let mut s = Session::start_with(&env, "320x240@60", ValidationMode::Fatal, &[]);
    let mut client = s.connect();
    let fill = declaration(WireKind::UiFill, FILL);
    let backdrop = declaration(WireKind::UiFill, BACKDROP);
    let state = s.app.runtime.state_mut();
    state.set_policy_shaders(DeclaredShaders::new(Box::new(|inbox| {
        Box::new(Checks(inbox))
    })));
    state.set_policy_pipelines(helper.pipelines());
    state.declare_policy_shader(fill.clone());
    state.declare_policy_shader(backdrop.clone());
    let nodes: [(u32, &[u8], Vec<f32>); 2] = [
        (3, &fill.key, vec![0.0, 0.5, 1.0, 1.0]),
        (5, &backdrop.key, Vec::new()),
    ];
    state.apply_commands(
        vec![
            Command::ResetDeclarations,
            filled_decoration(&nodes, Some(UiFill::Solid(RED.0))),
        ],
        4,
    );
    s.map_white_window(&mut client);
    let behind = only_window(&s);
    let decorated = map_decorated(&mut s, &mut client);
    s.until(&mut client, "the decorated window shows", |s, _| {
        (s.app.runtime.state().windows)
            .shown_at(decorated)
            .is_some()
    });
    let place = |s: &mut Session, id: WindowId, (x, y): (f64, f64)| {
        let state = s.app.runtime.state_mut();
        let size = state.windows().rect(id).expect("its frame").size();
        let frame = Rect::new(Point::new(x, y), size).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    };
    place(&mut s, behind, (AT.0, AT.1 - 20.0));
    place(&mut s, decorated, AT);
    s.app.runtime.state_mut().redraw_moved();
    let drawn = |s: &Session, key: &DeclareShader| {
        (s.app.runtime.state().effect_uses).times_drawn(&key_of(key).0)
    };
    s.until(
        &mut client,
        "both fills drawn where the window rests",
        |s, _| {
            drawn(s, &fill) > 0
                && drawn(s, &backdrop) > 0
                && !s.app.runtime.state().redraw_pending()
                && s.settled()
        },
    );
    let (w, h) = WINDOW;
    let frame = (w, BAR + h);
    let (cached, reading) = ((w / 4, BAR / 2), (3 * w / 4, BAR / 2));
    let screen = s.screen(0, &second);
    let [r, g, b, _] = on_screen(&screen, cached);
    assert!(
        b > 200 && r < 50 && g > 60,
        "the cached fill on the screen: its sky blue, not [{r}, {g}, {b}]"
    );
    let [r, g, b, _] = on_screen(&screen, reading);
    assert!(
        b > 200 && r < 50 && g < 50,
        "the backdrop's fill on the screen: the red under it as blue, not [{r}, {g}, {b}]"
    );

    // The decorated window: the list's toplevel of its app id (the white one came first).
    client.bind_toplevel_list().expect("the toplevel list");
    s.until(&mut client, "the list tells of the window", |_, c| {
        (c.foreign_toplevels().iter()).any(|t| t.app_id == FILLED && t.dones > 0)
    });
    let index = (client.foreign_toplevels().iter())
        .position(|t| t.app_id == FILLED)
        .expect("the decorated window");
    let capture = client
        .capture_foreign_toplevel(index)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    let size = client
        .capture_constraints(capture)
        .expect("constraints")
        .size;
    assert_eq!(size, Some((frame.0 as u32, frame.1 as u32)), "the frame");
    let (pixels, _) = frame_sized(&mut s, &mut client, capture, frame);
    for y in 0..BAR {
        for x in 0..w {
            let got = pixel_of(&pixels, frame.0, (x, y));
            assert!(
                near(got, RED_PIXEL),
                "({x}, {y}): the decoration's red, not {got:?}"
            );
        }
    }
    assert_eq!(
        pixel_of(&pixels, frame.0, (w / 2, BAR + h / 2)),
        [255; 4],
        "the client"
    );
    let shown = (s.app.runtime.state().windows().get(decorated))
        .expect("the window")
        .window()
        .clone();
    assert!(
        s.app.runtime.holds_shared_layer(&shown, Scale120::ONE),
        "dressed, from the share's decorated layer"
    );
    drop((shown, client));
    s.end();
    drop(second);
    drop(helper_device);
    env.finish();
}

/// Codex F6 of the plan review (judgment-log 144.3: the share's layer has a key of its own,
/// `LayerRoot::Shared`): while the expo shows the window's thumbnail, copied from the window's
/// decorated layer drawn with the card's pieces (the emergency frame's shadow among them), a
/// share of the window keeps its own layer: a commit that blackens the client's corner, the
/// thumbnail copied again before the share's next frame, is told as that corner alone.
#[test]
fn a_share_is_told_only_what_changed_while_its_windows_card_draws() {
    let env = GpuTestEnv::new("a_share_is_told_only_what_changed_while_its_windows_card_draws");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = map_decorated_window(&mut s, &mut client);
    let window = only_window(&s);
    groups_on_a_row(&mut s, &[(window, 1)]);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let output = first_output(&s);
    let state = s.app.runtime.state_mut();
    // The modes' CPU watch, which is not what this test looks at, never ends the expo of a
    // debug build on a machine that other tests share.
    (state.declared_overviews).set_meter(std::rc::Rc::new(Untimed));
    assert!(
        state.open_declared_by_action("expo", Opening::default()),
        "named"
    );
    assert_eq!(
        (s.app.runtime.state().overview_shown()).map(|(_, on)| on),
        Some(output),
        "the default package's expo opens"
    );
    let shown = (s.app.runtime.state().windows().get(window))
        .expect("the window")
        .window()
        .clone();
    let card = |s: &Session| {
        let state = s.app.runtime.state();
        assert_eq!(
            state.overview_shown().map(|(_, on)| on),
            Some(output),
            "the expo ended: {:?}",
            state.overview_cpu_stops()
        );
        s.app.runtime.card_thumbnail_content(&shown, Scale120::ONE)
    };
    s.until(&mut client, "the expo is open, the card drawn", |s, _| {
        let state = s.app.runtime.state();
        state.overview_phase() == Phase::Active
            && !state.overview_needs_frame(output)
            && !state.declared_draw_needs_frame(output)
            && card(s).is_some()
    });

    // The session's first frame (drawn whole) once the card is drawn.
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (pixels, damage) = frame_of(&mut s, &mut client, capture);
    assert_eq!(damage, [(0, 0, FRAME.0, FRAME.1)], "the first frame, whole");
    assert!(client_white(&pixels), "the client at the inset");
    let before = card(&s).expect("the card's thumbnail");
    client
        .fill(toplevel, [0, 0, 0, 255], [0, 0, 8, 8])
        .expect("the corner's commit");
    s.until(
        &mut client,
        "the card's thumbnail is copied again",
        |s, _| card(s).is_some_and(|now| now > before),
    );
    let (pixels, damage) = frame_of(&mut s, &mut client, capture);
    assert_eq!(
        damage,
        [(INSET.0, INSET.1, 8, 8)],
        "only what changed, the card drawn between"
    );
    assert_eq!(
        pixel(&pixels, (INSET.0 + 4, INSET.1 + 4)),
        [0, 0, 0, 255],
        "the corner is black"
    );
    assert!(
        s.app.runtime.holds_shared_layer(&shown, Scale120::ONE),
        "the share's decorated layer"
    );
    drop((shown, client));
    s.end();
    env.finish();
}
