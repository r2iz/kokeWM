// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U4, 4.12) of the decorations' elements with the recording renderer and
//! Smithay's damage tracker: each paint's element in the scene's order, the ids across
//! revisions, the damage of a changed revision (only what changed: a color, a smaller text,
//! a shrunk shadow, a gone part), the motion's maps, the text's whole pixels and subpixel
//! offsets at five scales, Aero's place, the opaque region of an opaque square fill only,
//! one output frame's budget of draw operations, and the pieces mapped with their window
//! under an effect.

use std::collections::HashMap;
use std::sync::Arc;

use koke_geom::{Point, Scale120};
use koke_ui::{
    Animator, Blend, Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, Icon,
    Insets, LayoutInput, Length, Look, Node, NodeId, Part, PointerState, Selection, Shadow, Style,
    Text, TextAlign, TextPaint, TextSize, Tree, UiScene, Vec2, WindowFacts, WindowSize, layout,
};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Element;
use smithay::backend::renderer::{Color32F, ImportMem};
use smithay::utils::{Physical, Rectangle, Scale, Transform};

use super::place::TextAt;
use super::{
    UiDraw, UiElement, UiElementIds, UiElementKey, UiImage, UiOps, UiPiece, UiPlace, UiTextBands,
    UiTextRun, UiUnder, bent_elements, scene_elements, scene_pieces, ui_elements,
};
use crate::elements::scene::EffectNamespace;
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};
use crate::wm::WindowId;

fn window() -> WindowId {
    WindowId::from_parts(7, 1)
}

/// The app's side for tests: plain premultiplied colors, the opacity as the texture's tint,
/// a text's raster of a width by its text (a band per 8 rows), an image of 4×4.
struct TestDraw {
    renderer: RecordingRenderer,
    textures: HashMap<(String, u32), RecordingTexture>,
    asked: Vec<(NodeId, u8)>,
    app_icon_content: Option<u64>,
    /// Whether it draws the shapes' shadows (a share of a window's frame does not).
    shadows: bool,
}

impl TestDraw {
    fn new() -> Self {
        Self {
            renderer: RecordingRenderer::new(),
            textures: HashMap::new(),
            asked: Vec::new(),
            app_icon_content: None,
            shadows: true,
        }
    }

    fn texture(&mut self, w: u32, h: u32) -> RecordingTexture {
        self.renderer
            .import_memory(
                &vec![0; (w * h * 4) as usize],
                Fourcc::Abgr8888,
                (w as i32, h as i32).into(),
                false,
            )
            .expect("a texture")
    }
}

impl UiDraw<RecordingTexture> for TestDraw {
    fn shape_color(&self, color: Color, opacity: f32, _tint: Color) -> Color32F {
        let [r, g, b, a] = color.rgba().map(|c| f32::from(c) / 255.0);
        let a = a * opacity;
        Color32F::new(r * a, g * a, b * a, a)
    }

    fn texture_tint(&self, opacity: f32, _tint: Color) -> [f32; 4] {
        [opacity; 4]
    }

    fn text(&mut self, run: &UiTextRun<'_>) -> Option<UiTextBands<RecordingTexture>> {
        self.asked.push((run.node, run.subpixel_x));
        let s = run.scale.as_f64();
        let w = (run.paint.text.len() as f64 * 10.0 * s).ceil() as u32;
        let h = (25.0 * s).ceil() as u32;
        let mut bands = Vec::new();
        let mut y = 0;
        while y < h {
            let rows = (h - y).min(8);
            let key = (run.paint.text.clone(), y);
            let texture = match self.textures.get(&key) {
                Some(t) => t.clone(),
                None => {
                    let t = self.texture(w, rows);
                    self.textures.insert(key, t.clone());
                    t
                }
            };
            bands.push((texture, y, rows));
            y += rows;
        }
        Some(UiTextBands {
            identity: run.paint.text.len() as u64,
            size: (w, h),
            bands,
            alpha: 1.0,
            under: None,
        })
    }

    fn draws_shadows(&self) -> bool {
        self.shadows
    }

    fn image(&mut self, _key: &[u8]) -> Option<UiImage<RecordingTexture>> {
        Some(UiImage {
            texture: self.texture(4, 4),
            size: (4, 4),
        })
    }

    fn window_app_icon(
        &mut self,
        _window: WindowId,
        _logical: f64,
        _scale: Scale120,
    ) -> Option<(UiImage<RecordingTexture>, u64)> {
        let content = self.app_icon_content?;
        Some((
            UiImage {
                texture: self.texture(64, 32),
                size: (64, 32),
            },
            content,
        ))
    }
}

/// The parts of the test's decoration.
#[derive(Clone)]
struct Parts {
    title: &'static str,
    bar: Color,
    corner_radius: f32,
    shadow: f32,
    with_icon: bool,
    rotation: f32,
    /// The bar's draw-only offset across (a motion of the bar alone, none of its children).
    bar_moved: f32,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            title: "kokeWM terminal",
            bar: Color(0x2222_22AA),
            corner_radius: 4.0,
            shadow: 10.0,
            with_icon: true,
            rotation: 0.0,
            bar_moved: 0.0,
        }
    }
}

/// A bar (fill, border, shadow) with a title, a close icon and an image, over the client.
fn scene(parts: &Parts) -> UiScene {
    let title = Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
        grow: Some(1.0),
        color: Some(Color(0xFFFF_FFFF)),
        rotation: Some(parts.rotation),
        ..Style::default()
    });
    let mut bar_children = vec![title];
    if parts.with_icon {
        bar_children.push(Node::new(5, Content::Icon(Icon::Close)).with_style(Style {
            width: Some(Length::Px(16.0)),
            color: Some(Color(0xFFFF_FFFF)),
            ..Style::default()
        }));
    }
    bar_children.push(Node::new(6, Content::Image(vec![9; 32])).with_style(Style {
        width: Some(Length::Px(16.0)),
        ..Style::default()
    }));
    let bar = Node::boxed(2, bar_children).with_style(Style {
        height: Some(Length::Px(28.0)),
        fill: Some(Fill::Solid(parts.bar)),
        border_width: Some(1.0),
        border_color: Some(Color(0x4444_44FF)),
        corner_radius: Some(parts.corner_radius),
        shadows: Some(vec![Shadow {
            color: Color(0x0000_0080),
            radius: parts.shadow,
            offset_x: 0.0,
            offset_y: 2.0,
            spread: 0.0,
            blend: None,
        }]),
        ..Style::default()
    });
    let root = Node::boxed(1, vec![bar, Node::new(4, Content::ClientArea)]).with_style(Style {
        direction: Some(Direction::Column),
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
        title: parts.title,
        ..WindowFacts::default()
    };
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: 300,
            height: 100,
        },
        &FixedAdvance::default(),
    );
    UiScene::new(
        &tree,
        &selection,
        &layout(&input),
        &facts,
        &MovedBar(parts.bar_moved),
    )
}

/// A motion that moves the bar (node 2) by its value across, its children at rest.
struct MovedBar(f32);

impl Animator for MovedBar {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        (node == NodeId(2) && self.0 != 0.0).then(|| Look {
            offset: Vec2 {
                x: target.offset.x + self.0,
                y: target.offset.y,
            },
            ..target.clone()
        })
    }
}

fn place(wire: u32) -> UiPlace {
    UiPlace {
        window: window(),
        origin: Point::new(20.0, 30.0),
        scale: Scale120::from_wire(wire).expect("a scale"),
    }
}

fn elements(
    parts: &Parts,
    draw: &mut TestDraw,
    ids: &mut UiElementIds,
) -> Vec<UiElement<RecordingRenderer>> {
    scene_elements(&scene(parts), &place(120), draw, ids)
}

fn kinds(elements: &[UiElement<RecordingRenderer>]) -> Vec<&'static str> {
    elements
        .iter()
        .map(|e| match e {
            UiElement::Shape(_) | UiElement::Opaque(..) => "shape",
            UiElement::Plane(_) => "plane",
            UiElement::Aero(_) => "aero",
        })
        .collect()
}

#[test]
fn each_paint_is_an_element_front_to_back() {
    let mut draw = TestDraw::new();
    let mut ids = UiElementIds::default();
    let elements = elements(&Parts::default(), &mut draw, &mut ids);
    // Back to front: the bar's shadow, fill, border; the title's 4 bands (25 rows); the
    // icon's 2 strokes; the image.
    let mut expected = vec![
        "shape", "shape", "shape", "plane", "plane", "plane", "plane",
    ];
    expected.extend(["shape", "shape", "plane"]);
    expected.reverse();
    assert_eq!(kinds(&elements), expected);
    assert_eq!(ids.len(), 10);
    for element in &elements {
        assert!(
            element.opaque_regions(Scale::from(1.0)).is_empty(),
            "no opaque region"
        );
    }
}

/// A new revision keeps every element's id; only the element that changed changes its
/// commit.
#[test]
fn ids_stay_across_revisions_and_commits_follow_what_is_drawn() {
    let mut draw = TestDraw::new();
    let mut ids = UiElementIds::default();
    let before = elements(&Parts::default(), &mut draw, &mut ids);
    let after = elements(
        &Parts {
            bar: Color(0x5555_55AA),
            ..Parts::default()
        },
        &mut draw,
        &mut ids,
    );
    assert_eq!(before.len(), after.len());
    let mut changed = Vec::new();
    for (i, (b, a)) in before.iter().zip(&after).enumerate() {
        assert_eq!(b.id(), a.id());
        if b.current_commit() != a.current_commit() {
            changed.push(i);
        }
    }
    let fill = after.len() - 2;
    assert_eq!(changed, [fill], "only the bar's fill");
}

/// The damage of each frame after the first, through Smithay's damage tracker.
fn damage_of(scenes: &[Parts]) -> Vec<Vec<Rectangle<i32, Physical>>> {
    let mut draw = TestDraw::new();
    let mut ids = UiElementIds::default();
    let mut tracker = OutputDamageTracker::new((400, 200), 1.0, Transform::Normal);
    let mut damages = Vec::new();
    for parts in scenes {
        let elements = elements(parts, &mut draw, &mut ids);
        let (damage, _) = tracker.damage_output(1, &elements).expect("a mode");
        damages.push(damage.cloned().unwrap_or_default());
    }
    damages.remove(0);
    damages
}

fn geometry_of(
    parts: &Parts,
    pick: impl Fn(&[UiElement<RecordingRenderer>]) -> usize,
) -> Rectangle<i32, Physical> {
    let mut draw = TestDraw::new();
    let mut ids = UiElementIds::default();
    let elements = elements(parts, &mut draw, &mut ids);
    elements[pick(&elements)].geometry(Scale::from(1.0))
}

fn covers(damage: &[Rectangle<i32, Physical>], r: Rectangle<i32, Physical>) -> bool {
    let area = |r: Rectangle<i32, Physical>| i64::from(r.size.w) * i64::from(r.size.h);
    let covered: i64 = damage
        .iter()
        .filter_map(|d| d.intersection(r))
        .map(area)
        .sum();
    covered >= area(r)
}

#[test]
fn a_still_revision_damages_nothing() {
    let damage = damage_of(&[Parts::default(), Parts::default()]);
    assert!(damage[0].is_empty(), "{damage:?}");
}

#[test]
fn a_changed_color_damages_its_element_only() {
    let changed = Parts {
        bar: Color(0x5555_55AA),
        ..Parts::default()
    };
    let damage = damage_of(&[Parts::default(), changed.clone()]);
    let fill = geometry_of(&changed, |e| e.len() - 2);
    assert!(covers(&damage[0], fill));
    let shadow = geometry_of(&changed, |e| e.len() - 1);
    let outside = Rectangle::new(
        (shadow.loc.x, shadow.loc.y + shadow.size.h - 2).into(),
        (shadow.size.w, 2).into(),
    );
    assert!(
        damage[0].iter().all(|d| d.intersection(outside).is_none()),
        "nothing past the fill: {damage:?}"
    );
}

/// A smaller title damages where the longer one was (no old glyph is left).
#[test]
fn a_smaller_text_damages_its_old_geometry() {
    let short = Parts {
        title: "ko",
        ..Parts::default()
    };
    let damage = damage_of(&[Parts::default(), short]);
    let old_text = geometry_of(&Parts::default(), |e| e.len() - 4);
    assert!(covers(&damage[0], old_text), "{damage:?} {old_text:?}");
}

/// A shrunk shadow damages its old reach.
#[test]
fn a_shrunk_shadow_damages_its_old_reach() {
    let small = Parts {
        shadow: 2.0,
        ..Parts::default()
    };
    let damage = damage_of(&[Parts::default(), small]);
    let old = geometry_of(&Parts::default(), |e| e.len() - 1);
    assert!(covers(&damage[0], old), "{damage:?} {old:?}");
}

/// C-51: a motion of the bar alone moves its title, its icon and its image with it (their
/// nodes have no motion of their own): the damage covers each of them where it was and where
/// it is drawn now.
#[test]
fn motion_damages_moved_descendants() {
    let moved = Parts {
        bar_moved: 24.0,
        ..Parts::default()
    };
    let damage = damage_of(&[Parts::default(), moved.clone()]);
    // Front to back: the image, the icon's 2 strokes, the title's 4 bands.
    for i in 0..7 {
        let before = geometry_of(&Parts::default(), |_| i);
        let after = geometry_of(&moved, |_| i);
        assert_ne!(before, after, "element {i} moved with the bar");
        assert!(
            covers(&damage[0], before),
            "element {i} where it was: {damage:?} {before:?}"
        );
        assert!(
            covers(&damage[0], after),
            "element {i} where it is: {damage:?} {after:?}"
        );
    }
}

/// A part that goes damages its old geometry.
#[test]
fn a_gone_part_damages_its_old_geometry() {
    let without = Parts {
        with_icon: false,
        ..Parts::default()
    };
    let damage = damage_of(&[Parts::default(), without]);
    let icon = geometry_of(&Parts::default(), |_| 1);
    assert!(covers(&damage[0], icon), "{damage:?} {icon:?}");
}

/// A turned node maps its text's planes; a still one draws its raster where it lies.
#[test]
fn a_turned_node_maps_its_text() {
    let mut draw = TestDraw::new();
    let mut ids = UiElementIds::default();
    let still = elements(&Parts::default(), &mut draw, &mut ids);
    let turned = elements(
        &Parts {
            rotation: 30.0,
            ..Parts::default()
        },
        &mut draw,
        &mut ids,
    );
    let text = still.len() - 4;
    assert_eq!(still[text].id(), turned[text].id());
    assert_ne!(
        still[text].current_commit(),
        turned[text].current_commit(),
        "the map is drawn"
    );
    assert_ne!(
        still[text].geometry(Scale::from(1.0)),
        turned[text].geometry(Scale::from(1.0))
    );
}

/// Aero's items (a backdrop, a gradient, a blend other than normal) draw nothing yet (U8),
/// and their node's other parts draw as usual.
#[test]
fn aero_items_are_left_to_aero() {
    use super::aero::ClientLeftOut;
    let draws = |item: &koke_ui::Item| super::aero::draws(item, &ClientLeftOut::default());
    let mut item = scene(&Parts::default()).items()[0].clone();
    assert!(!draws(&item));
    item.blend = Blend::Add;
    assert!(draws(&item));
    item.blend = Blend::Normal;
    item.paint = koke_ui::Paint::Fill(Fill::Gradient(koke_ui::Gradient {
        shape: None,
        stops: Vec::new(),
    }));
    assert!(draws(&item));
}

/// The text's raster lands on whole physical px, its subpixel offset the rest in quarters,
/// at five scales (the table's values are the box's left edge times the scale).
#[test]
fn a_text_lands_on_whole_px_with_its_quarters_at_five_scales() {
    let paint = TextPaint {
        text: "kokeWM".into(),
        family: koke_ui::FontFamily::default(),
        size: 20.0,
        weight: 400,
        color: Color::WHITE,
        align: TextAlign::Start,
        overflow: koke_ui::Overflow::Ellipsis,
        measured: TextSize {
            width: 60.0,
            height: 25.0,
            baseline: 20.0,
        },
    };
    let frame = koke_ui::UiRect::new(
        Point::new(3.25, 1.5),
        koke_geom::Size::new(100.0, 28.0).expect("a size"),
    )
    .expect("a box");
    // Left 20 + 3.25 × s, top 30 + (1.5 + (28 - 25) / 2) × s; 4.875 + 20 rounds a whole
    // px up (3.5 quarters).
    let at = |x, y, subpixel_x| TextAt { x, y, subpixel_x };
    let rows = [
        (120, at(23, 33, 1)),
        (150, at(24, 34, 0)),
        (180, at(25, 35, 0)),
        (240, at(26, 36, 2)),
        (360, at(29, 39, 3)),
    ];
    for (wire, expected) in rows {
        assert_eq!(
            place(wire).text_origin(frame, &paint),
            expected,
            "scale {wire}/120"
        );
    }
    let centered = TextPaint {
        align: TextAlign::Center,
        ..paint.clone()
    };
    assert_eq!(place(120).text_origin(frame, &centered).x, 43);
    let ended = TextPaint {
        align: TextAlign::End,
        measured: TextSize {
            width: 500.0,
            ..paint.measured
        },
        ..paint
    };
    assert_eq!(
        place(120).text_origin(frame, &ended).x,
        23,
        "a run wider than its box starts at its left"
    );
}

/// Review (m6-plan 4.12): an output that drew nothing in a loop (no damage, no frame) keeps
/// its decorations' ids, so that its next frame damages only what changed.
#[test]
fn an_id_stays_through_loops_no_output_drew() {
    let mut ids = UiElementIds::default();
    let key = UiElementKey {
        window: window(),
        node: NodeId(1),
        part: Part::Fill,
        piece: 0,
    };
    let kept = ids.id(key);
    // Loops in which no output drew: nothing drops an id but its node's or window's going.
    assert_eq!(ids.id(key), kept, "a loop that drew nothing keeps the id");
    assert_eq!(ids.len(), 1);
}

/// The ids of the nodes kept stay, the others are dropped; an unmap drops its window's.
#[test]
fn ids_are_retained_and_forgotten() {
    let mut ids = UiElementIds::default();
    let key = |node| UiElementKey {
        window: window(),
        node: NodeId(node),
        part: Part::Fill,
        piece: 0,
    };
    let kept = ids.id(key(1));
    let gone = ids.id(key(2));
    ids.retain(|k| k.node != NodeId(2));
    assert_eq!(ids.id(key(1)), kept);
    assert_eq!(ids.len(), 1);
    assert_ne!(ids.id(key(2)), gone, "a node that comes back gets a new id");
    ids.forget_window(window());
    assert_eq!(ids.len(), 0);
}

/// J-4134, m6-plan 4.12: an opaque fill with square corners drawn where it lies is opaque
/// over its whole pixels (relative to its element's geometry); a translucent or rounded one,
/// or one an effect maps, is not.
#[test]
fn an_opaque_square_fill_is_opaque_where_it_lies() {
    let opaque = Parts {
        bar: Color(0x2222_22FF),
        corner_radius: 0.0,
        ..Parts::default()
    };
    let mut draw = TestDraw::new();
    let mut ids = UiElementIds::default();
    let drawn = elements(&opaque, &mut draw, &mut ids);
    let fill = &drawn[drawn.len() - 2];
    let UiElement::Opaque(_, region) = fill else {
        panic!("the bar's fill is opaque: {fill:?}");
    };
    let geometry = fill.geometry(Scale::from(1.0));
    // The bar is 300 × 28 at (20, 30): its geometry has a pixel around it.
    assert_eq!(
        *region,
        Rectangle::new(
            (20 - geometry.loc.x, 30 - geometry.loc.y).into(),
            (300, 28).into()
        )
    );
    assert_eq!(
        fill.opaque_regions(Scale::from(1.0)).to_vec(),
        vec![*region]
    );
    let others = drawn
        .iter()
        .filter(|e| !e.opaque_regions(Scale::from(1.0)).is_empty())
        .count();
    assert_eq!(others, 1, "the fill alone");

    for (why, parts) in [
        (
            "rounded",
            Parts {
                corner_radius: 2.0,
                ..opaque.clone()
            },
        ),
        (
            "translucent",
            Parts {
                bar: Color(0x2222_22FE),
                ..opaque.clone()
            },
        ),
    ] {
        let drawn = elements(&parts, &mut TestDraw::new(), &mut UiElementIds::default());
        assert!(
            drawn
                .iter()
                .all(|e| e.opaque_regions(Scale::from(1.0)).is_empty()),
            "{why}: no opaque region"
        );
    }

    let pieces = pieces_of(&opaque, &mut UiOps::per_frame());
    let map = koke_geom::Affine2::translation(3.0, 0.0).homography();
    let under = UiUnder {
        map: &map,
        alpha: 1.0,
        effects: EffectNamespace::default(),
    };
    let mapped = ui_elements::<RecordingRenderer>(&pieces, Some(under));
    assert!(
        mapped
            .iter()
            .all(|e| e.opaque_regions(Scale::from(1.0)).is_empty()),
        "mapped: no opaque region"
    );
}

fn pieces_of(parts: &Parts, ops: &mut UiOps) -> Vec<UiPiece<RecordingTexture>> {
    scene_pieces(
        &scene(parts),
        &place(120),
        &mut TestDraw::new(),
        &mut UiElementIds::default(),
        ops,
        false,
    )
}

/// m6-plan 4.11 (J-4141): one output frame's draw operations bound its pieces, the front
/// ones drawn first; the emergency frame draws from its own share first, then from the rest.
#[test]
fn a_frames_budget_leaves_out_the_back_and_keeps_the_emergency_share() {
    let mut draw = TestDraw::new();
    let mut ids = UiElementIds::default();
    let all = scene_pieces(
        &scene(&Parts::default()),
        &place(120),
        &mut draw,
        &mut ids,
        &mut UiOps::per_frame(),
        false,
    );
    assert_eq!(all.len(), 10);
    let id = |piece: &UiPiece<RecordingTexture>| match piece {
        UiPiece::Shape { id, .. } | UiPiece::Plane { id, .. } => id.clone(),
        other => panic!("no Aero item here: {other:?}"),
    };

    let mut ops = UiOps::new(5, 2);
    let decoration = scene_pieces(
        &scene(&Parts::default()),
        &place(120),
        &mut draw,
        &mut ids,
        &mut ops,
        false,
    );
    assert_eq!(
        decoration.iter().map(id).collect::<Vec<_>>(),
        all[..3].iter().map(id).collect::<Vec<_>>(),
        "the front three, the share kept"
    );
    assert_eq!(ops.cut(), 7);

    let emergency = scene_pieces(
        &scene(&Parts::default()),
        &place(120),
        &mut draw,
        &mut ids,
        &mut ops,
        true,
    );
    assert_eq!(emergency.len(), 2, "the emergency frame's share");
    assert_eq!(ops.cut(), 15);

    let mut ops = UiOps::new(12, 2);
    let emergency = scene_pieces(
        &scene(&Parts::default()),
        &place(120),
        &mut draw,
        &mut ids,
        &mut ops,
        true,
    );
    assert_eq!(emergency.len(), 10, "its share, then the rest");
    assert!(
        ops.take(false) && ops.take(false),
        "two of the rest are left"
    );
    assert!(!ops.take(false) && !ops.take(true), "then none");
}

/// Judgment-log 145 (W2C-1 of the W2 review): pieces moved into a bent layer or a ghost's
/// image by as far as the coordinates go (`i32::MIN` px, which the move's negation does not
/// fit) are moved without negating it in `i32`: each kind of piece is moved, none panics.
#[test]
fn pieces_moved_as_far_as_the_coordinates_go_are_moved_without_overflow() {
    let pieces = pieces_of(&Parts::default(), &mut UiOps::per_frame());
    for by in [(i32::MIN, 0), (0, i32::MIN), (i32::MIN, i32::MIN)] {
        let moved = bent_elements::<RecordingRenderer>(&pieces, by);
        assert!(moved.len() <= pieces.len(), "moved by {by:?}: {moved:?}");
    }
}

/// Under an effect (a window fx moves and fades, m4-plan E6), the pieces move with the
/// window's map after their own, fade with its alpha, and are named in the output's effect
/// namespace, the same names every frame.
#[test]
fn under_an_effect_the_pieces_move_and_fade_with_their_window() {
    let pieces = pieces_of(&Parts::default(), &mut UiOps::per_frame());
    let plain = ui_elements::<RecordingRenderer>(&pieces, None);
    let map = koke_geom::Affine2::translation(10.0, 5.0).homography();
    let under = UiUnder {
        map: &map,
        alpha: 0.5,
        effects: EffectNamespace::default().overview(3),
    };
    let mapped = ui_elements::<RecordingRenderer>(&pieces, Some(under));
    let again = ui_elements::<RecordingRenderer>(&pieces, Some(under));
    assert_eq!(plain.len(), mapped.len());
    for ((p, m), a) in plain.iter().zip(&mapped).zip(&again) {
        assert_ne!(p.id(), m.id(), "named apart from the plain elements");
        assert_eq!(m.id(), a.id(), "the same names every frame");
        assert_eq!(m.current_commit(), a.current_commit());
        let (pg, mg) = (p.geometry(Scale::from(1.0)), m.geometry(Scale::from(1.0)));
        let moved = mg.loc - pg.loc;
        assert!(
            (9..=11).contains(&moved.x) && (4..=6).contains(&moved.y),
            "{pg:?} → {mg:?}"
        );
        match (p, m) {
            (UiElement::Shape(p), UiElement::Shape(m)) => {
                let alpha = |s: &super::SdfShape| match s {
                    super::SdfShape::Fill { color, .. }
                    | super::SdfShape::Border { color, .. }
                    | super::SdfShape::Shadow { color, .. }
                    | super::SdfShape::Segment { color, .. } => color.a(),
                };
                assert!((alpha(m.shape()) - alpha(p.shape()) * 0.5).abs() < 1e-6);
            }
            (UiElement::Plane(p), UiElement::Plane(m)) => {
                assert_eq!(m.effect().tint, p.effect().tint.map(|c| c * 0.5));
            }
            (p, m) => panic!("the same kinds: {p:?} {m:?}"),
        }
    }
}

#[test]
fn a_tilt_projects_the_decoration_and_shadow_after_their_own_maps() {
    let pieces = pieces_of(
        &Parts {
            rotation: 0.2,
            ..Parts::default()
        },
        &mut UiOps::per_frame(),
    );
    assert!(pieces.iter().any(UiPiece::is_shadow));
    for yaw in [0.4, std::f64::consts::FRAC_PI_2, 2.4] {
        let map = koke_geom::Projective::rotation_y(yaw)
            .then(&koke_geom::Projective::perspective(800.0))
            .plane();
        let under = UiUnder {
            map: &map,
            alpha: 1.0,
            effects: EffectNamespace::default(),
        };
        let drawn = ui_elements::<RecordingRenderer>(&pieces, Some(under));
        if yaw == std::f64::consts::FRAC_PI_2 {
            assert!(drawn.is_empty(), "edge-on: {drawn:?}");
            continue;
        }
        assert_eq!(pieces.len(), drawn.len());
        for (piece, element) in pieces.iter().zip(&drawn) {
            match (piece, element) {
                (UiPiece::Shape { map: own, .. }, UiElement::Shape(shape)) => {
                    assert_eq!(shape.place().map, own.homography().then(&map));
                }
                (UiPiece::Plane { effect, .. }, UiElement::Plane(plane)) => {
                    assert_eq!(plane.effect().transform, effect.transform.then(&map));
                }
                _ => panic!("unexpected projected piece: {element:?}"),
            }
        }
    }
}

/// Judgment-log 144.7 (Codex's review of S4, 8; J-11574): a drawer that draws no shapes'
/// shadows (a share of a window's frame) gets them left out before they take the budget's draw
/// operations: the pieces behind them still get theirs, in their order, the planes too; a
/// shadow mixed by a blend is a shadow.
#[test]
fn a_drawer_without_shadows_leaves_them_out_before_the_budget() {
    let mut draw = TestDraw::new();
    let mut ids = UiElementIds::default();
    let all = scene_pieces(
        &scene(&Parts::default()),
        &place(120),
        &mut draw,
        &mut ids,
        &mut UiOps::per_frame(),
        false,
    );
    let id = |piece: &UiPiece<RecordingTexture>| match piece {
        UiPiece::Shape { id, .. } | UiPiece::Plane { id, .. } => id.clone(),
        other => panic!("no Aero item here: {other:?}"),
    };
    let others: Vec<_> = all.iter().filter(|p| !p.is_shadow()).map(id).collect();
    assert!(others.len() < all.len(), "the bar casts a shadow");
    draw.shadows = false;
    let mut ops = UiOps::new(others.len(), 0);
    let kept = scene_pieces(
        &scene(&Parts::default()),
        &place(120),
        &mut draw,
        &mut ids,
        &mut ops,
        false,
    );
    assert_eq!(
        kept.iter().map(id).collect::<Vec<_>>(),
        others,
        "no shadow; the rest in order"
    );
    assert_eq!(
        ops.cut(),
        0,
        "the budget counted no shadow: no piece left out"
    );
    assert!(
        kept.iter().any(|p| matches!(p, UiPiece::Plane { .. })),
        "the planes stay"
    );
    let shadow = all.into_iter().find(UiPiece::is_shadow).expect("a shadow");
    let mixed = UiPiece::Blended {
        blend: koke_render::ops::BlendMode::Multiply,
        inner: Box::new(shadow),
    };
    assert!(mixed.is_shadow(), "mixed by a blend");
}
#[test]
fn a_rectangular_app_icon_is_centered_without_stretching() {
    use koke_geom::{OutputPhysical, Point, Rect, Size};

    let frame: Rect<f64, OutputPhysical> =
        Rect::new(Point::new(10.0, 20.0), Size::new(16.0, 16.0).unwrap()).unwrap();
    let contained = super::contain_icon(frame, (64, 32)).unwrap();
    assert_eq!(contained.origin(), Point::new(10.0, 24.0));
    assert_eq!(contained.size(), Size::new(16.0, 8.0).unwrap());
}

#[test]
fn a_replacement_app_icon_updates_the_plane_commit_at_the_same_geometry() {
    use koke_geom::{Rect, Size};
    use koke_ui::{Item, Paint};

    let mut draw = TestDraw::new();
    let item = Item {
        node: NodeId(99),
        part: Part::Content,
        paint: Paint::WindowAppIcon,
        frame: Rect::new(Point::new(10.0, 20.0), Size::new(16.0, 16.0).unwrap()).unwrap(),
        corner_radius: 3.0,
        transform: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        opacity: 0.5,
        tint: Color(0xFFFF_FFFF),
        blend: Blend::Normal,
    };
    let place = UiPlace {
        window: window(),
        origin: Point::new(0.0, 0.0),
        scale: Scale120::from_wire(150).unwrap(),
    };
    let mut ids = UiElementIds::default();
    let mut draw_icon = |content| {
        draw.app_icon_content = content;
        let mut pieces = Vec::new();
        super::item_pieces_of(&item, &place, &mut draw, &mut ids, &mut pieces);
        pieces
    };
    assert!(draw_icon(None).is_empty());
    let first = draw_icon(Some(1));
    let next = draw_icon(Some(2));
    let [UiPiece::Plane { effect, .. }] = first.as_slice() else {
        panic!("the icon plane");
    };
    assert_eq!(effect.area.rect.origin(), Point::new(12.5, 30.0));
    assert_eq!(effect.area.rect.size(), Size::new(20.0, 10.0).unwrap());
    assert_eq!(effect.area.radii.0, [3.75; 4]);
    assert_eq!(effect.tint, [0.5; 4]);
    let first = ui_elements::<RecordingRenderer>(&first, None);
    let next = ui_elements::<RecordingRenderer>(&next, None);
    assert_eq!(first[0].id(), next[0].id());
    assert_ne!(first[0].current_commit(), next[0].current_commit());
}
