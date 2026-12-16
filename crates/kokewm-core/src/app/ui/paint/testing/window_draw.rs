// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's decoration drawn in a test on the recording renderer's textures: the fixture's
//! output frame (its fills drawn by a test shader), and the pieces of the window's shares and
//! screenshots made where they are made (`captures::window_pieces`, `shots::pieces_at`); the
//! revisions they are drawn from, and what kinds of pieces they hold.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use koke_render::{UserDrawKey, UserFillDraw, UserVertex};
use koke_resource::census::Census;
use koke_ui::{
    Backdrop, Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, LayoutInput,
    Length, Node, PointerState, Selection, ShaderFill, Shadow, Sides, Style, Text, Tree,
    WindowFacts, WindowSize, layout,
};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem as _;

use super::RecordingStore;
use crate::app::policy::images::{ImageBudget, ImageStore};
use crate::app::ui::paint::captures::{ShareSpot, Undressed, window_pieces};
use crate::app::ui::paint::cards::CardPieces;
use crate::app::ui::paint::decorations::{UiPaint, UiShows};
use crate::app::ui::paint::fills::{FillShader, FillStore, FillsFrame};
use crate::app::ui::paint::frames::{AtRest, attach_with_fills};
use crate::app::ui::paint::images::ImageCopy;
use crate::app::ui::paint::shots::{ShotPieces, pieces_at};
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::testing::library;
use crate::app::ui::text_cache::{ShotViewer, TextViewer, UiTextureStore};
use crate::app::window_layers::bent::testing::{INSETS, framed_casting};
use crate::elements::effect::SdfShape;
use crate::elements::ui::{UiOps, UiPiece};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordingError, RecordingTexture};
use crate::wm::WindowId;

/// The windows' client area.
pub(crate) const SIZE: (i32, i32) = (96, 64);
/// The key of the test's UI fill shader.
pub(crate) const SHADER: [u8; 32] = [7; 32];

/// The shadow [`framed_in`] casts.
pub(crate) fn dark_shadow() -> Shadow {
    Shadow {
        color: Color(0x0000_00C0),
        radius: 12.0,
        offset_x: 0.0,
        offset_y: 4.0,
        spread: 0.0,
        blend: None,
    }
}

/// A frame of `color` (opaque), with a bar styled by `bar`, casting a dark shadow.
pub(crate) fn framed_in(color: Color, bar: Option<Style>) -> UiSceneRevision {
    framed_casting(
        (SIZE.0 as u32, SIZE.1 as u32),
        color,
        bar,
        vec![dark_shadow()],
    )
}

/// A bar filled by the test's UI fill shader.
pub(crate) fn shader_bar() -> Style {
    Style {
        fill: Some(Fill::Shader(ShaderFill {
            key: SHADER.to_vec(),
            params: vec![0.5],
            animated: false,
        })),
        ..Style::default()
    }
}

/// A bar of glass, tinted.
pub(crate) fn glass_bar() -> Style {
    Style {
        backdrop: Some(Backdrop {
            blur_radius: 12.0,
            saturation: None,
            tint: Color(0xFFFF_FF40),
            under_client: None,
        }),
        ..Style::default()
    }
}

/// A decoration of a window of [`SIZE`] titled `title` inside the theme's insets
/// (`bent::testing::INSETS`): its decorated box drawn as `look` says (its fill, its shadows),
/// and over the top inset a bar of `children` (between the side insets).
pub(crate) fn framed_bar(title: &str, look: Style, children: Vec<Node>) -> UiSceneRevision {
    let bar = Node::boxed(2, children).with_style(Style {
        height: Some(Length::Px(INSETS.top as f32)),
        ..Style::default()
    });
    let client = Node::new(4, Content::ClientArea).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    let root = Node::boxed(1, vec![bar, client]).with_style(Style {
        direction: Some(Direction::Column),
        padding: Some(Sides {
            top: 0.0,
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
    let facts = WindowFacts {
        title,
        ..WindowFacts::default()
    };
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: SIZE.0 as u32,
            height: SIZE.1 as u32,
        },
        &FixedAdvance::default(),
    );
    let laid = layout(&input);
    UiSceneRevision::new(tree, selection, laid, &facts)
}

/// The window's title (node 3), white, growing to fill its bar, styled by `style` besides.
pub(crate) fn title_node(style: Style) -> Node {
    Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
        grow: Some(1.0),
        color: Some(Color::WHITE),
        ..style
    })
}

/// The window's app icon (node 5) of 16 logical px.
pub(crate) fn app_icon_node() -> Node {
    Node::new(5, Content::WindowAppIcon).with_style(Style {
        width: Some(Length::Px(16.0)),
        height: Some(Length::Px(16.0)),
        ..Style::default()
    })
}

/// The recording renderer's UI textures, and fill caches of its textures.
#[derive(Default)]
pub(crate) struct Store {
    pub(crate) ui: RecordingStore,
    fills: HashSet<u64>,
    queued: RefCell<Vec<u64>>,
}

impl UiTextureStore for Store {
    type Texture = RecordingTexture;
    type Error = RecordingError;

    fn upload(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        counted: koke_resource::census::Tracked,
    ) -> Result<RecordingTexture, RecordingError> {
        self.ui.upload(width, height, pixels, counted)
    }

    fn holds(&self, texture: &RecordingTexture) -> bool {
        self.ui.holds(texture)
    }
}

impl FillStore for Store {
    type Texture = RecordingTexture;

    fn holds_fill(&self, texture: &RecordingTexture) -> bool {
        self.fills.contains(&texture.id())
    }
    fn fill_pending(&self, texture: &RecordingTexture) -> bool {
        self.queued.borrow().contains(&texture.id())
    }
    fn fill_pipeline_ready(&self, _: &UserDrawKey) -> bool {
        true
    }
    fn create_fill(&mut self, size: (u32, u32)) -> Result<RecordingTexture, String> {
        let pixels = vec![0; size.0 as usize * size.1 as usize * 4];
        let texture = (self.ui.renderer)
            .import_memory(
                &pixels,
                Fourcc::Abgr8888,
                (size.0 as i32, size.1 as i32).into(),
                false,
            )
            .map_err(|e| format!("{e:?}"))?;
        self.fills.insert(texture.id());
        Ok(texture)
    }
    fn queue_fill(&mut self, texture: &RecordingTexture, _: UserFillDraw) -> Result<(), String> {
        self.queued.borrow_mut().push(texture.id());
        Ok(())
    }
    fn cancel_fill(&mut self, texture: &RecordingTexture) {
        self.queued.borrow_mut().retain(|t| *t != texture.id());
    }
}

/// The draw path of a test, of the recording renderer's textures.
pub(crate) struct Draw {
    pub(crate) paint: UiPaint<RecordingTexture>,
    pub(crate) images: ImageStore<ImageCopy<RecordingTexture>>,
    pub(crate) store: Store,
}

impl Draw {
    pub(crate) fn new() -> Self {
        let census = Census::default();
        Self {
            paint: UiPaint::new(&census, library()),
            images: ImageStore::new(&census, ImageBudget::PLAN),
            store: Store::default(),
        }
    }

    /// `window` shows `revision`.
    pub(crate) fn publish(&mut self, window: WindowId, revision: &UiSceneRevision) {
        self.paint
            .published(window, Some(UiShows::Decoration(revision.clone())));
    }

    /// The fixture's first output's frame of its scene, its fills drawn by the test's shader
    /// (reading the backdrop if `backdrop`): the pieces it made become its latest; then the
    /// fill redraws it asked for are queued (their textures made).
    pub(crate) fn output_frame(&mut self, fixture: &mut Fixture, backdrop: bool) {
        let id = fixture.output_ids()[0];
        let out = fixture.state().output_frame(id).expect("the output");
        let mut scene = fixture.state_mut().scene_for(id);
        let shaders = |key: &[u8; 32]| {
            (*key == SHADER).then_some(FillShader {
                pipeline: UserDrawKey {
                    shader: [9; 32],
                    vertex: UserVertex::Plane,
                },
                backdrop,
            })
        };
        let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
        let fills = FillsFrame {
            store: &self.store,
            shaders: &shaders,
            now,
            output: id,
        };
        attach_with_fills(
            &mut self.paint,
            &mut self.images,
            &self.store,
            id,
            &out,
            &mut scene,
            &AtRest,
            None,
            Some(&fills),
        );
        self.paint.queue_fills(id, &mut self.store);
    }

    /// The pieces of `window`'s shares made at `spot`, within a frame's budget.
    pub(crate) fn share(
        &mut self,
        fixture: &Fixture,
        window: WindowId,
        spot: &ShareSpot,
    ) -> Result<CardPieces<RecordingTexture>, Undressed> {
        let of = (fixture.state().windows().get(window))
            .expect("the window")
            .window()
            .clone();
        window_pieces(
            &mut self.paint,
            &mut self.images,
            &self.store,
            window,
            &of,
            spot,
            &AtRest,
            &mut UiOps::per_frame(),
            TextViewer::Share(spot.scale()),
        )
        .map(|(pieces, _)| pieces)
    }

    /// The pieces of `window`'s screenshot `viewer` made at `spot`.
    pub(crate) fn shot(
        &mut self,
        fixture: &Fixture,
        window: WindowId,
        spot: &ShareSpot,
        viewer: ShotViewer,
    ) -> Result<ShotPieces<RecordingTexture>, Undressed> {
        let of = (fixture.state().windows().get(window))
            .expect("the window")
            .window()
            .clone();
        pieces_at(
            &mut self.paint,
            &mut self.images,
            &self.store,
            window,
            &of,
            spot,
            &AtRest,
            viewer,
        )
    }

    /// One loop of the draw path's own: the text worker's exchange and the uploads.
    pub(crate) fn run(&mut self) {
        self.paint.run(&mut self.store, &mut self.images);
    }
}

/// The colors of the fill shapes of `pieces` (premultiplied), front to back.
pub(crate) fn fill_colors<T>(pieces: &[UiPiece<T>]) -> Vec<[f32; 4]> {
    pieces
        .iter()
        .filter_map(|p| match p {
            UiPiece::Shape {
                shape: SdfShape::Fill { color, .. },
                ..
            } => Some(color.components()),
            _ => None,
        })
        .collect()
}

/// What kind each of `pieces` is: a glass's "tint" (a shape clipped), a "shadow", a "shape",
/// a "plane" (a text, a text's shadow, an image), a "glass", a "fill" (a gradient, an image's
/// or a shader's) or a "blended" piece.
pub(crate) fn kinds<T>(pieces: &[UiPiece<T>]) -> Vec<&'static str> {
    pieces
        .iter()
        .map(|p| match p {
            UiPiece::Shape { clip: Some(_), .. } => "tint",
            UiPiece::Shape {
                shape: SdfShape::Shadow { .. },
                ..
            } => "shadow",
            UiPiece::Shape { .. } => "shape",
            UiPiece::Plane { .. } => "plane",
            UiPiece::Glass(_) => "glass",
            UiPiece::Fill(_) => "fill",
            UiPiece::Blended { .. } => "blended",
        })
        .collect()
}
