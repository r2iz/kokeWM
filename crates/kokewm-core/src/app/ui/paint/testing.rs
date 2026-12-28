// SPDX-License-Identifier: GPL-3.0-or-later
//! The draw path's test rig: the recording renderer as a generation of UI textures, a
//! decoration's revision of a title bar, and one of a glass bar with its glass as a closed
//! window's ghost holds it (judgment-log 139); a window's decoration drawn for its output frame,
//! its shares and its screenshots ([`window_draw`]).

pub(crate) mod window_draw;

use std::collections::HashMap;
use std::sync::Arc;

use koke_resource::census::Tracked;
use koke_ui::{
    Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, Insets, LayoutInput,
    Length, Node, PointerState, Selection, Style, Text, TextShadow, Tree, WindowFacts, WindowSize,
    layout,
};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem;

use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::UiTextureStore;
use crate::testkit::recording::{RecordingError, RecordingRenderer, RecordingTexture};

/// The recording renderer as a generation of UI textures: it holds the textures it made (and
/// their census rows).
#[derive(Default)]
pub(crate) struct RecordingStore {
    pub(crate) renderer: RecordingRenderer,
    held: HashMap<u64, Tracked>,
}

impl UiTextureStore for RecordingStore {
    type Texture = RecordingTexture;
    type Error = RecordingError;

    fn upload(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        counted: Tracked,
    ) -> Result<RecordingTexture, RecordingError> {
        let t = self.renderer.import_memory(
            pixels,
            Fourcc::Abgr8888,
            (width as i32, height as i32).into(),
            false,
        )?;
        self.held.insert(t.id(), counted);
        Ok(t)
    }

    fn holds(&self, texture: &RecordingTexture) -> bool {
        self.held.contains_key(&texture.id())
    }
}

/// A bar with the window's title (node 3) and, if `image` names one, an image (node 5),
/// for a window of 300 × 100.
pub(crate) fn decoration(title: &str, image: Option<&[u8]>) -> UiSceneRevision {
    decoration_for(title, image, (300, 100))
}

/// [`decoration`] for a window of `size`.
pub(crate) fn decoration_for(
    title: &str,
    image: Option<&[u8]>,
    size: (u32, u32),
) -> UiSceneRevision {
    decoration_with(title, image, size, Color(0x2222_22AA))
}

/// [`decoration_for`] with a bar of `bar`.
pub(crate) fn decoration_with(
    title: &str,
    image: Option<&[u8]>,
    size: (u32, u32),
    bar: Color,
) -> UiSceneRevision {
    titled(
        title,
        TitleLook::default(),
        image,
        size,
        bar,
        Shadows::default(),
    )
}

/// The text shadows of [`decoration_shadowed`]'s bar (its children inherit them) and of its
/// title (over the bar's).
#[derive(Clone, Debug, Default)]
pub(crate) struct Shadows {
    pub(crate) bar: Option<Vec<TextShadow>>,
    pub(crate) title: Option<Vec<TextShadow>>,
}

/// [`decoration`] with `shadows` (m8-plan 3.1).
pub(crate) fn decoration_shadowed(title: &str, shadows: Shadows) -> UiSceneRevision {
    decoration_shadowed_dimmed(title, shadows, Color::WHITE, None)
}

/// [`decoration_shadowed`] for a window of `size`.
pub(crate) fn decoration_shadowed_for(
    title: &str,
    shadows: Shadows,
    size: (u32, u32),
) -> UiSceneRevision {
    let look = TitleLook::default();
    titled(title, look, None, size, Color(0x2222_22AA), shadows)
}

/// [`decoration_shadowed`] with its title in `color` at `opacity` (`None`: opaque; J-8404).
pub(crate) fn decoration_shadowed_dimmed(
    title: &str,
    shadows: Shadows,
    color: Color,
    opacity: Option<f32>,
) -> UiSceneRevision {
    let look = TitleLook {
        color,
        opacity,
        ..TitleLook::default()
    };
    titled(title, look, None, (300, 100), Color(0x2222_22AA), shadows)
}

/// [`decoration`] without its title: the bar (node 2) has no child (a title that left).
pub(crate) fn decoration_untitled() -> UiSceneRevision {
    let bar = Node::boxed(2, Vec::new()).with_style(Style {
        height: Some(Length::Px(28.0)),
        fill: Some(Fill::Solid(Color(0x2222_22AA))),
        ..Style::default()
    });
    revision_of(bar, "", (300, 100), None)
}

/// [`decoration_for`] (titled `title`) whose root's corners are rounded by `radius` logical
/// px: the client area's lower corners round with them.
pub(crate) fn decoration_rounded(title: &str, size: (u32, u32), radius: f32) -> UiSceneRevision {
    let bar = Node::boxed(
        2,
        vec![
            Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
                grow: Some(1.0),
                color: Some(Color::WHITE),
                ..Style::default()
            }),
        ],
    )
    .with_style(Style {
        height: Some(Length::Px(28.0)),
        fill: Some(Fill::Solid(Color(0x2222_22AA))),
        ..Style::default()
    });
    revision_of(bar, title, size, Some(radius))
}

/// [`decoration_for`] with the title set at `font_size` logical px.
pub(crate) fn decoration_with_font(
    title: &str,
    size: (u32, u32),
    font_size: f32,
) -> UiSceneRevision {
    let look = TitleLook {
        font_size: Some(font_size),
        ..TitleLook::default()
    };
    titled(
        title,
        look,
        None,
        size,
        Color(0x2222_22AA),
        Shadows::default(),
    )
}

/// The title node's own looks in [`titled`].
#[derive(Clone, Copy, Debug)]
struct TitleLook {
    font_size: Option<f32>,
    color: Color,
    opacity: Option<f32>,
}

impl Default for TitleLook {
    fn default() -> Self {
        Self {
            font_size: None,
            color: Color::WHITE,
            opacity: None,
        }
    }
}

fn titled(
    title: &str,
    look: TitleLook,
    image: Option<&[u8]>,
    size: (u32, u32),
    bar: Color,
    shadows: Shadows,
) -> UiSceneRevision {
    let mut bar_children = vec![
        Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
            grow: Some(1.0),
            color: Some(look.color),
            font_size: look.font_size,
            opacity: look.opacity,
            text_shadows: shadows.title,
            ..Style::default()
        }),
    ];
    if let Some(key) = image {
        bar_children.push(
            Node::new(5, Content::Image(key.to_vec())).with_style(Style {
                width: Some(Length::Px(16.0)),
                ..Style::default()
            }),
        );
    }
    let bar = Node::boxed(2, bar_children).with_style(Style {
        height: Some(Length::Px(28.0)),
        fill: Some(Fill::Solid(bar)),
        text_shadows: shadows.bar,
        ..Style::default()
    });
    revision_of(bar, title, size, None)
}

/// The revision of a decoration of `bar` (28 px tall) over the client area, for a window of
/// `size` titled `title`, its root's corners rounded by `corner_radius` if given.
fn revision_of(
    bar: Node,
    title: &str,
    (width, height): (u32, u32),
    corner_radius: Option<f32>,
) -> UiSceneRevision {
    let root = Node::boxed(1, vec![bar, Node::new(4, Content::ClientArea)]).with_style(Style {
        direction: Some(Direction::Column),
        corner_radius,
        ..Style::default()
    });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: Insets {
                top: 28,
                right: 0,
                bottom: 0,
                left: 0,
            },
            root,
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let facts = WindowFacts {
        title,
        ..WindowFacts::default()
    };
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize { width, height },
        &FixedAdvance::default(),
    );
    let laid = layout(&input);
    UiSceneRevision::new(tree, selection, laid, &facts)
}

/// The UI decorations of `state`'s windows in `scene` (output `output`'s frame) given their
/// pieces of the recording renderer's textures, at rest, as the runtime gives them of its own
/// (`State::paint_ui_decorations`): the GPU tests' references (m6-plan U6: every decoration,
/// the emergency frame's too, is a UI tree's). A text not shaped yet is left out.
#[cfg(feature = "gpu-tests")]
pub(crate) fn attach_recorded(
    state: &mut crate::app::State,
    output: crate::input::OutputId,
    scene: &mut crate::elements::scene::SceneSnapshot,
) {
    attach_recorded_in(state, output, scene, None);
}

/// [`attach_recorded`], the glasses of the decorations and the clients made and admitted as
/// `aero` lets them.
pub(crate) fn attach_recorded_in(
    state: &mut crate::app::State,
    output: crate::input::OutputId,
    scene: &mut crate::elements::scene::SceneSnapshot,
    aero: Option<&mut crate::elements::ui::aero::AeroFrame>,
) {
    use super::decorations::{UiPaint, UiShows};
    use super::frames::{AtRest, attach};
    use crate::app::policy::images::{ImageBudget, ImageStore};

    state.follow_emergency_frames();
    let Some(out) = state.output_frame(output) else {
        return;
    };
    let census = koke_resource::census::Census::default();
    let mut paint = UiPaint::new(&census, crate::app::ui::text_cache::testing::library());
    for w in &scene.windows {
        let Some(window) = w.decoration.as_ref().map(|d| d.ui.window) else {
            continue;
        };
        let shows = state.decoration_revision(window).cloned().map(|revision| {
            if state.shows_emergency_frame(window) {
                UiShows::Emergency(revision)
            } else {
                UiShows::Decoration(revision)
            }
        });
        paint.published(window, shows);
    }
    let mut images = ImageStore::new(&census, ImageBudget::PLAN);
    let store = RecordingStore::default();
    attach(
        &mut paint,
        &mut images,
        &store,
        output,
        &out,
        scene,
        &AtRest,
        aero,
    );
}

/// A decoration of a window of `size` inside the theme's insets
/// (`app::window_layers::bent::testing::framed`: an opaque red frame) whose bar is a glass of
/// 12 logical px, tinted.
pub(crate) fn glassy(size: (i32, i32)) -> UiSceneRevision {
    use koke_ui::Backdrop;

    crate::app::window_layers::bent::testing::framed(
        (size.0 as u32, size.1 as u32),
        Color(0xFF00_00FF),
        Some(Style {
            backdrop: Some(Backdrop {
                blur_radius: 12.0,
                saturation: None,
                tint: Color(0xFFFF_FF40),
                under_client: None,
            }),
            ..Style::default()
        }),
    )
}

/// Plain premultiplied colors (the tint ignored), no text or image, and an output's frame
/// whose glasses blur.
struct GlassDraw(crate::elements::ui::aero::AeroFrame);

impl crate::elements::ui::UiDraw<RecordingTexture> for GlassDraw {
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

    fn text(
        &mut self,
        _run: &crate::elements::ui::UiTextRun<'_>,
    ) -> Option<crate::elements::ui::UiTextBands<RecordingTexture>> {
        None
    }

    fn image(&mut self, _key: &[u8]) -> Option<crate::elements::ui::UiImage<RecordingTexture>> {
        None
    }

    fn aero(&mut self) -> Option<&mut crate::elements::ui::aero::AeroFrame> {
        Some(&mut self.0)
    }
}

/// The pieces of [`glassy`]'s decoration of a window of `size`, window `window`'s, as an
/// output of `scale` whose frame lets its glass blur draws them with its box at the output's
/// origin, front to back (its frame's fill, its glass and the glass's tint among them).
pub(crate) fn glassy_pieces(
    window: crate::wm::WindowId,
    size: (i32, i32),
    scale: koke_geom::Scale120,
) -> Vec<crate::elements::ui::UiPiece<RecordingTexture>> {
    use crate::elements::ui::aero::{AeroFrame, ClientCover};
    use crate::elements::ui::{UiElementIds, UiOps, UiPlace, scene_pieces};

    let mut draw = GlassDraw(AeroFrame::new((4000, 4000).into(), true));
    draw.0.window(window, ClientCover::none());
    let place = UiPlace {
        window,
        origin: koke_geom::Point::new(0.0, 0.0),
        scale,
    };
    scene_pieces(
        glassy(size).scene(),
        &place,
        &mut draw,
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    )
}

/// The glass of [`glassy`]'s decoration of a window of `size`, closed window `window`'s, as
/// an output of `scale` drew it with its box at the output's origin: what its ghost's image
/// (of that box, taken at `scale`) holds.
pub(crate) fn ghost_glass(
    window: crate::wm::WindowId,
    size: (i32, i32),
    scale: koke_geom::Scale120,
) -> crate::elements::ghost::GhostGlass {
    use crate::elements::ui::UiPiece;

    let pieces = glassy_pieces(window, size, scale);
    let glass = pieces
        .iter()
        .find_map(|p| match p {
            UiPiece::Glass(glass) => Some(glass),
            _ => None,
        })
        .expect("its glass");
    crate::elements::ghost::GhostGlass::of(glass.lie(), (0, 0), scale).expect("a ghost's glass")
}

/// A closed window's decoration's glass that lies at `rect` in its ghost's image (taken at a
/// scale of 1), square, blurred by `radius` px.
pub(crate) fn ghost_glass_at(
    rect: smithay::utils::Rectangle<i32, smithay::utils::Physical>,
    radius: f64,
) -> crate::elements::ghost::GhostGlass {
    use crate::elements::effect::{Radii, RoundedArea};
    use crate::elements::ui::UiElementKey;
    use crate::elements::ui::aero::{AeroFrame, GlassDrawn, GlassLie};

    let key = UiElementKey {
        window: crate::wm::WindowId::from_parts(78, 1),
        node: koke_ui::NodeId(rect.loc.x.unsigned_abs() + 1),
        part: koke_ui::Part::Backdrop,
        piece: 0,
    };
    let area = RoundedArea {
        rect: crate::geom_bridge::rect_from_smithay(rect)
            .expect("a rectangle")
            .to_f64(),
        radii: Radii::SQUARE,
    };
    let frame = AeroFrame::new((4000, 4000).into(), true);
    let glass = GlassLie::of_decoration(key, area, radius)
        .glass(
            &GlassDrawn::Lying,
            &[None],
            &frame,
            smithay::backend::renderer::element::Id::new,
        )
        .expect("a glass");
    let scale = koke_geom::Scale120::ONE;
    crate::elements::ghost::GhostGlass::of(glass.lie(), (0, 0), scale).expect("a ghost's glass")
}
