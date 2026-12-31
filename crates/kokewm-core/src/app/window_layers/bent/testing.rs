// SPDX-License-Identifier: GPL-3.0-or-later
//! The bent layers' test rig: a framed decoration (the theme's insets, so that the window
//! manager's frame and the decoration's box are the same; with a shadow for a closing
//! window's ghost: judgment-log 139), a kokeWM-decorated window, the pieces of a decoration
//! whose glasses blur, and a wobbly fling.

use std::sync::Arc;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_time::MonoTime;
use koke_ui::{
    Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, Insets, LayoutInput,
    Length, Node, PointerState, Selection, Shadow, Sides, Style, Tree, WindowFacts, WindowSize,
    layout,
};

use crate::app::ui::revision::UiSceneRevision;
use crate::elements::ui::aero::{AeroFrame, ClientCover, GlassDrawn};
use crate::elements::ui::{
    UiDraw, UiElementIds, UiImage, UiOps, UiPiece, UiPlace, UiTextBands, UiTextRun, scene_pieces,
};
use crate::testkit::client::{ClientToplevel, DecorationMode, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::RecordingTexture;
use crate::wm::WindowId;

/// The theme's insets (the emergency frame's: m6-plan 4.5), which the window manager frames a
/// window with while no host declared a tree.
pub(crate) const INSETS: Insets = Insets {
    top: 28,
    right: 3,
    bottom: 3,
    left: 3,
};

/// A decoration of a window of `size` (its client area) inside [`INSETS`]: its decorated box
/// filled with `frame` (opaque, square: under the client too), and, if `bar` is given, a node
/// over the top inset (between the side insets) styled by it.
pub(crate) fn framed(size: (u32, u32), frame: Color, bar: Option<Style>) -> UiSceneRevision {
    framed_casting(size, frame, bar, Vec::new())
}

/// [`framed`], its decorated box casting `shadows` (back to front: behind it, past its edges).
pub(crate) fn framed_casting(
    size: (u32, u32),
    frame: Color,
    bar: Option<Style>,
    shadows: Vec<Shadow>,
) -> UiSceneRevision {
    let look = Style {
        fill: Some(Fill::Solid(frame)),
        shadows: (!shadows.is_empty()).then_some(shadows),
        ..Style::default()
    };
    framed_looking(size, look, bar)
}

/// [`framed`], its decorated box drawn as `look` says (its fill, shadows, corners: its layout
/// is the frame's).
pub(crate) fn framed_looking(size: (u32, u32), look: Style, bar: Option<Style>) -> UiSceneRevision {
    let top = if bar.is_some() {
        0.0
    } else {
        INSETS.top as f32
    };
    let mut children = Vec::new();
    if let Some(style) = bar {
        children.push(Node::boxed(2, Vec::new()).with_style(Style {
            height: Some(Length::Px(INSETS.top as f32)),
            ..style
        }));
    }
    children.push(Node::new(4, Content::ClientArea).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    }));
    let root = Node::boxed(1, children).with_style(Style {
        direction: Some(Direction::Column),
        padding: Some(Sides {
            top,
            right: INSETS.right as f32,
            bottom: INSETS.bottom as f32,
            left: INSETS.left as f32,
        }),
        ..look
    });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: INSETS,
            root,
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let facts = WindowFacts::default();
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: size.0,
            height: size.1,
        },
        &FixedAdvance::default(),
    );
    let laid = layout(&input);
    UiSceneRevision::new(tree, selection, laid, &facts)
}

/// The colors of a test's pieces (premultiplied, untinted) and an output's Aero frame whose
/// glasses blur, of no texture.
struct AeroDraw(AeroFrame);

impl UiDraw<RecordingTexture> for AeroDraw {
    fn shape_color(
        &self,
        color: Color,
        opacity: f32,
        _tint: Color,
    ) -> smithay::backend::renderer::Color32F {
        let [r, g, b, a] = color.rgba().map(|c| f32::from(c) / 255.0);
        let a = a * opacity;
        smithay::backend::renderer::Color32F::new(r * a, g * a, b * a, a)
    }

    fn texture_tint(&self, opacity: f32, _tint: Color) -> [f32; 4] {
        [opacity; 4]
    }

    fn text(&mut self, _run: &UiTextRun<'_>) -> Option<UiTextBands<RecordingTexture>> {
        None
    }

    fn image(&mut self, _key: &[u8]) -> Option<UiImage<RecordingTexture>> {
        None
    }

    fn aero(&mut self) -> Option<&mut AeroFrame> {
        Some(&mut self.0)
    }
}

/// The pieces of `revision`, its decorated box's corner at `origin`, on an output of 400 × 300
/// at scale 1 whose glasses blur, drawn as `glasses` says.
pub(crate) fn aero_pieces(
    revision: &UiSceneRevision,
    origin: (f64, f64),
    glasses: GlassDrawn,
) -> Vec<UiPiece<RecordingTexture>> {
    let window = WindowId::from_parts(1, 1);
    let mut frame = AeroFrame::new((400, 300).into(), true);
    frame.window(window, ClientCover::none());
    frame.draws(window, glasses);
    let place = UiPlace {
        window,
        origin: Point::new(origin.0, origin.1),
        scale: Scale120::ONE,
    };
    scene_pieces(
        revision.scene(),
        &place,
        &mut AeroDraw(frame),
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    )
}

/// A white toplevel of `size` that kokeWM decorates (server-side), mapped; its id.
pub(crate) fn ssd(
    fixture: &mut Fixture,
    client: &mut TestClient,
    size: (i32, i32),
) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            crate::testkit::client::ShmContents::White {
                width: size.0,
                height: size.1,
            },
        )
        .expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    let id = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("a window");
    (toplevel, id)
}

pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
}

pub(crate) fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(std::time::Duration::from_millis(ms))
        .expect("a time")
}

/// Grabs window `id`, its frame resting at `from`, at `start` and drags it to `to` in 20 ms,
/// letting it go at 21 ms if `release`: the window manager has it at `to` (its frame). It
/// wobbles on the reference, `koke_anim::Wobbly` with Wayfire's springs.
pub(crate) fn fling(
    fixture: &mut Fixture,
    id: WindowId,
    from: Rect<f64, GlobalLogical>,
    to: Rect<f64, GlobalLogical>,
    start: MonoTime,
    release: bool,
) {
    let reference = crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE);
    fling_on(fixture, id, from, to, start, release, &reference);
}

/// [`fling`], window `id` wobbling on `choice`.
pub(crate) fn fling_on(
    fixture: &mut Fixture,
    id: WindowId,
    from: Rect<f64, GlobalLogical>,
    to: Rect<f64, GlobalLogical>,
    start: MonoTime,
    release: bool,
    choice: &crate::fx::SimulationChoice,
) {
    use crate::app::policy::bridge::Effect;
    use crate::wm::ops::WmOp;
    let state = fixture.state_mut();
    state.apply_effect(Effect::Wm(WmOp::Place(id, to)));
    let fx = state.fx_mut();
    let grip = Point::new(from.left() + 5.0, from.top() + 5.0);
    fx.grab(id, choice, from, Scale120::ONE, grip, start);
    fx.drag_to(id, to, Scale120::ONE, after(start, 20));
    if release {
        fx.release(id, after(start, 21));
    }
}

/// When a fling starts: the first point of the wobbly grid (k/240 s from the clock's origin)
/// 200 ms or more from now, so that its frames are the same on every run (as
/// `app::effects::mesh_gpu_tests` starts its flings: J-3647).
#[cfg(feature = "gpu-tests")]
pub(crate) fn fling_start() -> MonoTime {
    use koke_time::Clock as _;
    use std::time::Duration;
    const SECOND: u128 = 1_000_000_000;
    const GRID: u128 = 240;
    let earliest = (crate::app::clock::MonotonicClock.now().since_origin()
        + Duration::from_millis(200))
    .as_nanos();
    let point = (earliest * GRID).div_ceil(SECOND);
    let at = u64::try_from((point * SECOND).div_ceil(GRID)).expect("a time of this era");
    MonoTime::from_since_origin(Duration::from_nanos(at))
}

/// A CPU clock that does not move.
#[cfg(feature = "gpu-tests")]
#[derive(Debug)]
pub(crate) struct Untimed;

#[cfg(feature = "gpu-tests")]
impl crate::fx::CpuMeter for Untimed {
    fn taken(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}
