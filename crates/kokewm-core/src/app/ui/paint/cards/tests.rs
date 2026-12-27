// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of the overview's cards' pieces (judgment-log 142, K3: T3.3, T3.4): made in the output's
//! frame as the runtime makes it, for the windows a declared mode's thumbnail node shows; the
//! frame's own for a window it drew (at an alpha of 0 in place too), made where it rests for
//! a window of another workspace and a minimized one (the title, the glass's tint, no glass),
//! none for a client-side or fullscreen window; with the frame's shader fills, a fill that
//! reads the backdrop drawing its fallback; within a share of their own.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Homography, OutputPhysical, Point, Rect, Size};
use koke_render::{UserDrawKey, UserFillDraw, UserVertex};
use koke_resource::census::Census;
use koke_ui::{
    Backdrop, Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, LayoutInput,
    Length, Node, PointerState, Selection, ShaderFill, Sides, StateAtom, StateSet, Style, Text,
    Tree, WindowFacts, WindowSize, layout,
};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem as _;

use super::CardDecorations;
use crate::app::policy::bridge::Effect;
use crate::app::policy::images::{ImageBudget, ImageStore};
use crate::app::ui::paint::decorations::{UiPaint, UiShows};
use crate::app::ui::paint::fills::{FillShader, FillStore, FillsFrame};
use crate::app::ui::paint::frames::{AtRest, attach, attach_with_fills, attach_within};
use crate::app::ui::paint::images::ImageCopy;
use crate::app::ui::paint::testing::RecordingStore;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::UiTextureStore;
use crate::app::ui::text_cache::testing::library;
use crate::app::window_layers::bent::testing::{INSETS, ssd};
use crate::elements::declared::{NodeContent, SceneDeclared, SceneNode, SceneNodeWindow};
use crate::elements::scene::{SceneSnapshot, tree_origin_at};
use crate::elements::ui::{UiOps, UiPiece};
use crate::fx::InPlace;
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordingError, RecordingTexture};
use crate::wm::WindowId;
use crate::wm::groups::{GroupId, GroupSpec};
use crate::wm::ops::WmOp;

/// The windows' client area.
const SIZE: (i32, i32) = (96, 64);
/// The frame's color: opaque red.
const RED: Color = Color(0xFF00_00FF);
/// The key of the test's UI fill shader.
const SHADER: [u8; 32] = [7; 32];

/// A decoration of a window of [`SIZE`] inside [`INSETS`] (the emergency frame's, which the
/// window manager frames the window with): its box filled red, a bar over the top inset
/// styled by `bar`, holding the window's title if `title` is given.
fn framed(title: Option<&str>, bar: Style) -> UiSceneRevision {
    framed_holding(title, bar, StateSet::default())
}

/// [`framed`] of a window of whose atoms `states` hold.
fn framed_holding(title: Option<&str>, bar: Style, states: StateSet) -> UiSceneRevision {
    let children = match title {
        Some(_) => vec![
            Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
                grow: Some(1.0),
                color: Some(Color::WHITE),
                ..Style::default()
            }),
        ],
        None => Vec::new(),
    };
    let root = Node::boxed(
        1,
        vec![
            Node::boxed(2, children).with_style(Style {
                height: Some(Length::Px(INSETS.top as f32)),
                ..bar
            }),
            Node::new(4, Content::ClientArea).with_style(Style {
                grow: Some(1.0),
                ..Style::default()
            }),
        ],
    )
    .with_style(Style {
        direction: Some(Direction::Column),
        padding: Some(Sides {
            top: 0.0,
            right: INSETS.right as f32,
            bottom: INSETS.bottom as f32,
            left: INSETS.left as f32,
        }),
        fill: Some(Fill::Solid(RED)),
        ..Style::default()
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
        title: title.unwrap_or(""),
        states,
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
    UiSceneRevision::new(tree.clone(), selection, layout(&input), &facts)
}

/// A titled bar of glass, tinted.
fn glass_bar() -> Style {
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

/// A bar filled by the test's UI fill shader.
fn shader_bar() -> Style {
    Style {
        fill: Some(Fill::Shader(ShaderFill {
            key: SHADER.to_vec(),
            params: vec![0.5],
            animated: false,
        })),
        ..Style::default()
    }
}

/// The recording renderer's UI textures, and fill caches of its textures (the fills
/// counted as they are made and queued, with the state words of the draws queued).
#[derive(Default)]
struct Store {
    ui: RecordingStore,
    fills: HashSet<u64>,
    queued: RefCell<Vec<u64>>,
    made: usize,
    words: Vec<u32>,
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
        self.made += 1;
        Ok(texture)
    }
    fn queue_fill(&mut self, texture: &RecordingTexture, draw: UserFillDraw) -> Result<(), String> {
        self.queued.borrow_mut().push(texture.id());
        self.words.push(draw.state);
        Ok(())
    }
    fn cancel_fill(&mut self, texture: &RecordingTexture) {
        self.queued.borrow_mut().retain(|t| *t != texture.id());
    }
}

/// The draw path of a test, of the recording renderer's textures.
struct Draw {
    paint: UiPaint<RecordingTexture>,
    images: ImageStore<ImageCopy<RecordingTexture>>,
    store: Store,
}

impl Draw {
    fn new() -> Self {
        let census = Census::default();
        Self {
            paint: UiPaint::new(&census, library()),
            images: ImageStore::new(&census, ImageBudget::PLAN),
            store: Store::default(),
        }
    }

    /// `window` shows `revision`.
    fn publish(&mut self, window: WindowId, revision: &UiSceneRevision) {
        self.paint
            .published(window, Some(UiShows::Decoration(revision.clone())));
    }

    /// Makes the pieces of the output's scene with a declared node of `cards_of`
    /// ([`with_cards`]) and its cards' as the runtime does, looping until the texts are up
    /// (10 s): the last frame's scene and cards.
    fn frame(
        &mut self,
        fixture: &mut Fixture,
        cards_of: &[WindowId],
    ) -> (SceneSnapshot, CardDecorations<RecordingTexture>) {
        let id = fixture.output_id();
        let out = fixture.state().output_frame(id).expect("the output");
        for _ in 0..10_000 {
            let mut scene = scene_with_cards(fixture, cards_of);
            let cards = attach(
                &mut self.paint,
                &mut self.images,
                &self.store,
                id,
                &out,
                &mut scene,
                &AtRest,
                None,
            );
            let ran = self.paint.run(&mut self.store, &mut self.images);
            if !ran.drawn && ran.asked == 0 && self.paint.texts().usage().holders > 0 {
                let accounts = self.paint.service().accounts();
                if accounts.is_some_and(|a| a.requests.count == 0 && a.results.count == 0)
                    && self.paint.texts().usage().uploading == 0
                {
                    let mut scene = scene_with_cards(fixture, cards_of);
                    let cards = attach(
                        &mut self.paint,
                        &mut self.images,
                        &self.store,
                        id,
                        &out,
                        &mut scene,
                        &AtRest,
                        None,
                    );
                    return (scene, cards);
                }
            }
            drop(cards);
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the texts did not come");
    }
}

/// The output's scene with a declared node of `cards_of` ([`with_cards`]).
fn scene_with_cards(fixture: &mut Fixture, cards_of: &[WindowId]) -> SceneSnapshot {
    let id = fixture.output_id();
    let scene = fixture.state_mut().scene_for(id);
    with_cards(fixture, scene, cards_of)
}

/// A window the client decorates itself, mapped; its id.
fn csd(fixture: &mut Fixture, client: &mut TestClient) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Client))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: SIZE.0,
                height: SIZE.1,
            },
        )
        .expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    let id = (fixture.state().windows().iter().map(|(id, _)| id))
        .last()
        .expect("a window");
    (toplevel, id)
}

/// `scene` with a declared mode's node of the output's whole size that shows `windows` from
/// their thumbnails, where their frames rest, as `app::overview_draw` makes it.
fn with_cards(fixture: &Fixture, mut scene: SceneSnapshot, windows: &[WindowId]) -> SceneSnapshot {
    let state = fixture.state();
    let out = state.output_frame(fixture.output_id()).expect("the output");
    let size = out.physical_size();
    let clip = Rect::<f64, OutputPhysical>::from_size(
        Size::new(f64::from(size.w()), f64::from(size.h())).expect("a size"),
    );
    let windows = windows
        .iter()
        .map(|&wid| {
            let window = state
                .windows()
                .get(wid)
                .expect("the window")
                .window()
                .clone();
            let frame = state.windows.position(wid).expect("placed");
            SceneNodeWindow {
                loc: state.geometry_corner(&window, frame),
                projection: None,
                decoration: state.scene_decoration(wid, &window),
                window,
                id: smithay::backend::renderer::element::Id::new(),
                picture: None,
                alpha: 1.0,
                hides_in_place: false,
            }
        })
        .collect();
    scene.declared = Some(SceneDeclared {
        background: None,
        nodes: vec![SceneNode {
            part: 0,
            map: Homography::identity(),
            clip,
            tint: [1.0; 4],
            content: NodeContent::Thumbnails {
                windows,
                panels: false,
                card: false,
            },
        }],
    });
    scene
}

/// Where window `wid` of `scene`'s declared mode rests.
fn rest(scene: &SceneSnapshot, wid: WindowId) -> Point<f64, GlobalLogical> {
    let declared = scene.declared.as_ref().expect("the mode");
    let NodeContent::Thumbnails { windows, .. } = &declared.nodes[0].content else {
        unreachable!("a node of thumbnails");
    };
    (windows.iter())
        .find(|w| w.decoration.as_ref().is_some_and(|d| d.ui.window == wid))
        .map(|w| w.loc)
        .expect("a decorated card")
}

fn kinds<T>(pieces: &[UiPiece<T>]) -> Vec<&'static str> {
    pieces
        .iter()
        .map(|p| match p {
            UiPiece::Shape { clip: Some(_), .. } => "tint",
            UiPiece::Shape { .. } => "shape",
            UiPiece::Plane { .. } => "plane",
            UiPiece::Glass(_) => "glass",
            UiPiece::Fill(_) => "fill",
            UiPiece::Blended { .. } => "blended",
        })
        .collect()
}

/// Groups 1 and 2, the output showing 1; window `other` in group 2 (hidden by it).
fn on_another_workspace(fixture: &mut Fixture, other: WindowId) {
    let output = fixture.output_id();
    let state = fixture.state_mut();
    state.windows.declare_groups(vec![
        GroupSpec {
            id: GroupId(1),
            name: String::new(),
            head: None,
            cell: Some((0, 0)),
        },
        GroupSpec {
            id: GroupId(2),
            name: String::new(),
            head: None,
            cell: Some((1, 0)),
        },
    ]);
    state.apply_effect(Effect::Wm(WmOp::ShowGroup(output, Some(GroupId(1)))));
    state.apply_effect(Effect::Wm(WmOp::SetGroup(other, Some(GroupId(2)))));
    assert!(
        fixture.state().windows.hidden_by_group(other),
        "hidden by its group"
    );
}

/// T3.3 (judgment-log 142, review finding 7, D18, F11): the windows a declared mode's node
/// shows from their thumbnails get their cards' pieces in the frame that draws them: a window
/// the frame drew, the frame's own (the same `Rc` and tree's origin), at an alpha of 0 in place
/// too; a window of another workspace and a minimized one (which the window manager keeps
/// decorated), pieces made where they rest, with the title and the glass's tint and no glass;
/// a window the client decorates and a fullscreen one, none.
#[test]
fn an_overviews_card_windows_get_their_decorations_pieces() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, shown) = ssd(&mut fixture, &mut client, SIZE);
    let (_, other) = ssd(&mut fixture, &mut client, SIZE);
    let (minimize, minimized) = ssd(&mut fixture, &mut client, SIZE);
    let (_, client_side) = csd(&mut fixture, &mut client);
    let (full, fullscreen) = ssd(&mut fixture, &mut client, SIZE);
    on_another_workspace(&mut fixture, other);
    client.set_minimized(minimize).expect("a request");
    client.set_fullscreen(full).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(full).expect("acked");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");

    let mut draw = Draw::new();
    let titled = framed(Some("kokeWM"), glass_bar());
    for w in [shown, other, minimized, fullscreen] {
        draw.publish(w, &titled);
    }
    let in_scene = |scene: &SceneSnapshot, wid: WindowId| {
        (scene.windows.iter()).any(|w| w.decoration.as_ref().is_some_and(|d| d.ui.window == wid))
    };
    let cards_of = [shown, other, minimized, client_side, fullscreen];
    let scene = scene_with_cards(&mut fixture, &cards_of);
    assert!(in_scene(&scene, shown));
    assert!(
        !in_scene(&scene, other) && !in_scene(&scene, minimized),
        "not drawn in place"
    );
    for hidden in [other, minimized] {
        let window = fixture
            .state()
            .windows()
            .get(hidden)
            .expect("it")
            .window()
            .clone();
        assert!(
            fixture.state().scene_decoration(hidden, &window).is_some(),
            "F11: the window manager keeps its decoration while it is hidden"
        );
    }
    let (scene, cards) = draw.frame(&mut fixture, &cards_of);

    let latest = draw
        .paint
        .latest_pieces(shown, id)
        .expect("the frame drew it");
    let card = cards.of(shown).expect("a card");
    assert!(
        Rc::ptr_eq(card.pieces(), latest.pieces()),
        "the frame's own"
    );
    assert_eq!(card.tree(), latest.tree());

    for hidden in [other, minimized] {
        let card = cards.of(hidden).expect("a card of a hidden window");
        let window = fixture
            .state()
            .windows()
            .get(hidden)
            .expect("it")
            .window()
            .clone();
        assert_eq!(
            card.tree(),
            tree_origin_at(&window, rest(&scene, hidden), &out).expect("a place"),
            "made where it rests"
        );
        let kinds = kinds(card.pieces());
        assert!(kinds.contains(&"plane"), "its title: {kinds:?}");
        assert!(kinds.contains(&"tint"), "its glass's tint: {kinds:?}");
        assert!(kinds.contains(&"shape"), "its frame: {kinds:?}");
        assert!(!kinds.contains(&"glass"), "no glass: {kinds:?}");
    }
    assert!(cards.of(client_side).is_none(), "the client decorates it");
    assert!(cards.of(fullscreen).is_none(), "fullscreen: not decorated");

    // D18: drawn at an alpha of 0 in place, the frame still makes its pieces for the card.
    fixture.state_mut().fx_mut().set_in_place(Some(InPlace {
        alphas: [(shown, 0.0)].into(),
        front: None,
    }));
    let (scene, cards) = draw.frame(&mut fixture, &cards_of);
    let faded = (scene.windows.iter())
        .find(|w| w.decoration.as_ref().is_some_and(|d| d.ui.window == shown))
        .and_then(|w| w.visual.as_ref())
        .map(|v| v.alpha);
    assert_eq!(faded, Some(0.0), "at an alpha of 0 in place");
    let latest = draw
        .paint
        .latest_pieces(shown, id)
        .expect("the frame drew it");
    let card = cards.of(shown).expect("a card");
    assert!(
        Rc::ptr_eq(card.pieces(), latest.pieces()),
        "the frame's own at 0"
    );
}

#[test]
fn a_window_shown_only_on_a_cube_face_gets_its_decoration_pieces() {
    use crate::elements::scene::{SceneCover, SceneCube, SceneFace};
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::Id;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let mut draw = Draw::new();
    draw.publish(window, &framed(None, Style::default()));

    for declared in [true, false] {
        let mut scene = fixture.state_mut().scene_for(id);
        let windows = std::mem::take(&mut scene.windows);
        let tree = windows[0].tree_origin(&out).expect("a place");
        if declared {
            scene = with_cards(&fixture, scene, &[]);
            scene.declared.as_mut().unwrap().nodes[0].content = NodeContent::Face {
                windows,
                panels: true,
                fill: Id::new(),
                fold: None,
            };
        } else {
            scene.cube = Some(SceneCube {
                background: SceneCover {
                    id: Id::new(),
                    color: Color32F::BLACK,
                },
                faces: vec![SceneFace {
                    part: 0,
                    map: Homography::identity(),
                    fold: None,
                    brightness: 1.0,
                    fill: Id::new(),
                    windows,
                }],
            });
        }
        let cards = attach(
            &mut draw.paint,
            &mut draw.images,
            &draw.store,
            id,
            &out,
            &mut scene,
            &AtRest,
            None,
        );
        let card = cards.of(window).expect("the face window's decoration");
        assert_eq!(card.tree(), tree);
        assert!(
            kinds(card.pieces()).contains(&"shape"),
            "declared={declared}"
        );
    }
}

/// T3.3's fills (review finding 7 of judgment-log 142): a card made where its window rests
/// paints its shader fills with the frame's, so that the redraws it asks for are queued with
/// the frame's (`UiPaint::queue_fills` after the frame's pieces); a fill that reads the
/// backdrop draws its fallback on a card (it has no backdrop: nothing, and no texture).
#[test]
fn a_card_made_where_its_window_rests_paints_its_fills_with_the_frame() {
    for backdrop in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let (minimize, minimized) = ssd(&mut fixture, &mut client, SIZE);
        client.set_minimized(minimize).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let id = fixture.output_id();
        let out = fixture.state().output_frame(id).expect("the output");
        let mut draw = Draw::new();
        draw.publish(minimized, &framed(None, shader_bar()));
        let mut scene = scene_with_cards(&mut fixture, &[minimized]);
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
            store: &draw.store,
            shaders: &shaders,
            now,
            output: id,
        };
        let cards = attach_with_fills(
            &mut draw.paint,
            &mut draw.images,
            &draw.store,
            id,
            &out,
            &mut scene,
            &AtRest,
            None,
            Some(&fills),
        );
        assert!(cards.of(minimized).is_some(), "a card made where it rests");
        let queued = draw.paint.queue_fills(id, &mut draw.store);
        if backdrop {
            assert_eq!(draw.store.made, 0, "the fallback: no texture");
            assert!(!queued.redraw);
        } else {
            assert_eq!(
                draw.store.made, 1,
                "its cache's texture, made after the frame"
            );
            assert!(queued.redraw);
        }
    }
}

/// Judgment-log 144.4 (verify-feasibility A-3 (c)): the state word a UI fill's shader reads
/// holds the atoms of stage 3 alone (ABI version 1): a window that is hovered and captured
/// queues its fill's draw with hover's bit alone, as one hovered alone, so that a share changes
/// neither what a fill draws nor its cache.
#[test]
fn a_fills_state_word_leaves_captured_out() {
    let mut words = Vec::new();
    for states in [
        StateSet::of([StateAtom::Hovered, StateAtom::Captured]),
        StateSet::of([StateAtom::Hovered]),
    ] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let (minimize, minimized) = ssd(&mut fixture, &mut client, SIZE);
        client.set_minimized(minimize).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let id = fixture.output_id();
        let out = fixture.state().output_frame(id).expect("the output");
        let mut draw = Draw::new();
        draw.publish(minimized, &framed_holding(None, shader_bar(), states));
        let mut scene = scene_with_cards(&mut fixture, &[minimized]);
        let shaders = |key: &[u8; 32]| {
            (*key == SHADER).then_some(FillShader {
                pipeline: UserDrawKey {
                    shader: [9; 32],
                    vertex: UserVertex::Plane,
                },
                backdrop: false,
            })
        };
        let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
        let fills = FillsFrame {
            store: &draw.store,
            shaders: &shaders,
            now,
            output: id,
        };
        attach_with_fills(
            &mut draw.paint,
            &mut draw.images,
            &draw.store,
            id,
            &out,
            &mut scene,
            &AtRest,
            None,
            Some(&fills),
        );
        draw.paint.queue_fills(id, &mut draw.store);
        words.push(std::mem::take(&mut draw.store.words));
    }
    assert_eq!(
        words,
        [vec![1], vec![1]],
        "hover's bit alone, captured or not"
    );
}

/// F2b-a-9 (judgment-log 144.4): on one window, node and draw path, a still fill whose redraw
/// was drawn keeps its cache when the window's Captured state alone turns on (no new texture,
/// no redraw queued, the card's fill as it was); a hover change queues a redraw again.
#[test]
fn a_fills_cache_is_kept_when_only_captured_turns_on() {
    use smithay::backend::renderer::element::Element as _;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (minimize, minimized) = ssd(&mut fixture, &mut client, SIZE);
    client.set_minimized(minimize).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let mut draw = Draw::new();
    let shaders = |key: &[u8; 32]| {
        (*key == SHADER).then_some(FillShader {
            pipeline: UserDrawKey {
                shader: [9; 32],
                vertex: UserVertex::Plane,
            },
            backdrop: false,
        })
    };
    // A frame of the card of `states`: its fill's id and commit, if it draws one, and what
    // the frame queued.
    let frame = |fixture: &mut Fixture, draw: &mut Draw, states: StateSet| {
        draw.publish(minimized, &framed_holding(None, shader_bar(), states));
        let mut scene = scene_with_cards(fixture, &[minimized]);
        let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
        let fills = FillsFrame {
            store: &draw.store,
            shaders: &shaders,
            now,
            output: id,
        };
        let cards = attach_with_fills(
            &mut draw.paint,
            &mut draw.images,
            &draw.store,
            id,
            &out,
            &mut scene,
            &AtRest,
            None,
            Some(&fills),
        );
        let fill = (cards.of(minimized).expect("a card").pieces().iter()).find_map(|p| match p {
            UiPiece::Fill(fill) => Some((fill.id().clone(), fill.current_commit())),
            _ => None,
        });
        drop(cards);
        (fill, draw.paint.queue_fills(id, &mut draw.store).queued)
    };
    let hovered = StateSet::of([StateAtom::Hovered]);
    let (none, queued) = frame(&mut fixture, &mut draw, hovered);
    assert_eq!(
        (none, queued, draw.store.made),
        (None, 1, 1),
        "made, then drawn"
    );
    // The frame's submission drew the redraw.
    draw.store.queued.borrow_mut().clear();
    let (still, queued) = frame(&mut fixture, &mut draw, hovered);
    assert!(still.is_some(), "the cache's texture drawn");
    assert_eq!(queued, 0, "nothing new to draw");

    let captured = StateSet::of([StateAtom::Hovered, StateAtom::Captured]);
    let (shared, queued) = frame(&mut fixture, &mut draw, captured);
    assert_eq!(
        (shared, queued, draw.store.made),
        (still.clone(), 0, 1),
        "Captured alone: the same cache, nothing queued"
    );
    assert_eq!(draw.store.words, [1], "one redraw, of hover's bit");

    let (moved, queued) = frame(&mut fixture, &mut draw, StateSet::of([StateAtom::Captured]));
    assert_eq!(
        (queued, draw.store.made),
        (1, 1),
        "hover off: a redraw into the same texture"
    );
    assert_ne!(moved, still, "its commit moves with the redraw asked");
    assert_eq!(draw.store.words, [1, 0]);
}

/// T3.4 (judgment-log 142, D16): the cards' pieces come out of a share of draw operations of
/// their own: a frame whose windows take its share whole keeps every piece of theirs, and a
/// hidden window's card still gets all of its pieces; nothing is cut.
#[test]
fn card_pieces_never_cut_the_windows_own_decorations() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, shown) = ssd(&mut fixture, &mut client, SIZE);
    let (minimize, minimized) = ssd(&mut fixture, &mut client, SIZE);
    client.set_minimized(minimize).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let mut draw = Draw::new();
    let revision = framed(None, glass_bar());
    draw.publish(shown, &revision);
    draw.publish(minimized, &revision);
    let mut ample = scene_with_cards(&mut fixture, &[shown, minimized]);
    let cards = attach(
        &mut draw.paint,
        &mut draw.images,
        &draw.store,
        id,
        &out,
        &mut ample,
        &AtRest,
        None,
    );
    let own = draw
        .paint
        .latest_pieces(shown, id)
        .expect("drawn")
        .pieces()
        .len();
    let card = cards.of(minimized).expect("a card").pieces().len();
    assert!(own > 0 && card > 0);

    let mut tight = scene_with_cards(&mut fixture, &[shown, minimized]);
    let cards = attach_within(
        &mut draw.paint,
        &mut draw.images,
        &draw.store,
        id,
        &out,
        &mut tight,
        &AtRest,
        None,
        None,
        UiOps::new(own, 0),
    );
    assert_eq!(
        draw.paint
            .latest_pieces(shown, id)
            .expect("drawn")
            .pieces()
            .len(),
        own,
        "the window keeps its own"
    );
    assert_eq!(
        cards.of(minimized).expect("a card").pieces().len(),
        card,
        "the card has a share of its own"
    );
    assert_eq!(draw.paint.cut(), 0, "nothing cut");
}
