// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U4 → U5): a revision painted through the hand-off: its text from the text
//! cache once it is up (asked for before), its shapes' colors from the one path, at rest and
//! with the draw-only motion, which leaves the revision as it was.

use std::sync::Arc;

use koke_geom::{Point, Scale120};
use koke_ui::{
    Animator, Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, Insets,
    LayoutInput, Length, Look, Node, NodeId, PointerState, Selection, Style, Text, Tree,
    WindowFacts, WindowSize, layout,
};

use super::{Painter, revision_elements};
use crate::app::ui::paint::premultiplied;
use crate::app::ui::paint::testing::RecordingStore;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::TextCacheLimits;
use crate::app::ui::text_cache::testing::{Rig, window};
use crate::elements::effect::SdfShape;
use crate::elements::ui::{UiElement, UiElementIds, UiImage, UiPlace};
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};

const BAR: Color = Color(0x8040_2080);

fn revision() -> UiSceneRevision {
    let title = Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    let bar = Node::boxed(2, vec![title]).with_style(Style {
        height: Some(Length::Px(28.0)),
        fill: Some(Fill::Solid(BAR)),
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
        title: "kokeWM",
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
    let laid = layout(&input);
    UiSceneRevision::new(tree, selection, laid, &facts)
}

struct Fade;

impl Animator for Fade {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        (node == NodeId(2)).then(|| Look {
            opacity: 0.5,
            ..target.clone()
        })
    }
}

fn fill_color(elements: &[UiElement<RecordingRenderer>]) -> smithay::backend::renderer::Color32F {
    elements
        .iter()
        .find_map(|e| match e {
            UiElement::Shape(s) | UiElement::Opaque(s, _) => match s.shape() {
                SdfShape::Fill { color, .. } => Some(*color),
                _ => None,
            },
            UiElement::Plane(_) | UiElement::Aero(_) => None,
        })
        .expect("the bar's fill")
}

#[test]
fn a_revision_is_painted_through_the_text_cache_and_the_one_color_path() {
    let mut rig: Rig<RecordingTexture> = Rig::new(TextCacheLimits::default());
    let mut store = RecordingStore::default();
    let revision = revision();
    let place = UiPlace {
        window: window(1),
        origin: Point::new(10.0, 20.0),
        scale: Scale120::ONE,
    };
    let mut ids = UiElementIds::default();
    let no_images = |_: &[u8]| -> Option<UiImage<RecordingTexture>> { None };
    let paint = |rig: &mut Rig<RecordingTexture>,
                 store: &RecordingStore,
                 ids: &mut UiElementIds,
                 motion: Option<&dyn Animator>| {
        let mut painter = Painter {
            client_clip: None,
            texts: &mut rig.cache,
            store,
            images: no_images,
            icons: None,
            viewer: crate::app::ui::text_cache::TextViewer::Output(crate::input::OutputId(1)),
            aero: None,
            under: None,
            fills: None,
            unready: 0,
        };
        revision_elements::<RecordingRenderer>(&revision, motion, &place, &mut painter, ids)
    };
    let planes = |elements: &[UiElement<RecordingRenderer>]| {
        elements
            .iter()
            .filter(|e| matches!(e, UiElement::Plane(_)))
            .count()
    };

    let first = paint(&mut rig, &store, &mut ids, None);
    assert_eq!(planes(&first), 0, "the title is not up yet");
    let asked = rig.cache.take_requests();
    assert_eq!(asked.len(), 1, "it is asked for");
    for (slot, request) in asked {
        rig.worker.request(slot, request);
    }
    rig.pump();
    paint(&mut rig, &store, &mut ids, None);
    rig.upload_all(&mut store);
    let drawn = paint(&mut rig, &store, &mut ids, None);
    assert_eq!(planes(&drawn), 1, "the title's one band");
    let at_rest = premultiplied(BAR, 1.0, Color::WHITE);
    assert_eq!(fill_color(&drawn), at_rest);

    let moving = paint(&mut rig, &store, &mut ids, Some(&Fade));
    assert_eq!(fill_color(&moving), premultiplied(BAR, 0.5, Color::WHITE));
    assert_eq!(
        fill_color(&paint(&mut rig, &store, &mut ids, None)),
        at_rest,
        "unchanged"
    );
}

/// The title's color at another alpha (a spring of its `Color` as its window loses the
/// focus).
struct Faded(u8);

impl Animator for Faded {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        (node == NodeId(3)).then(|| Look {
            color: Color((target.color.0 & 0xFFFF_FF00) | u32::from(self.0)),
            ..target.clone()
        })
    }
}

/// J-4798: a text whose color springs in its alpha alone draws the raster it has, at that
/// alpha (its raster is of the color opaque): frame after frame, nothing is asked of the
/// worker again.
#[test]
fn a_text_that_fades_draws_its_raster_at_the_alpha() {
    let mut rig: Rig<RecordingTexture> = Rig::new(TextCacheLimits::default());
    let mut store = RecordingStore::default();
    let revision = revision();
    let place = UiPlace {
        window: window(1),
        origin: Point::new(10.0, 20.0),
        scale: Scale120::ONE,
    };
    let mut ids = UiElementIds::default();
    let no_images = |_: &[u8]| -> Option<UiImage<RecordingTexture>> { None };
    let mut paint = |rig: &mut Rig<RecordingTexture>,
                     store: &RecordingStore,
                     motion: Option<&dyn Animator>| {
        let mut painter = Painter {
            client_clip: None,
            texts: &mut rig.cache,
            store,
            images: no_images,
            icons: None,
            viewer: crate::app::ui::text_cache::TextViewer::Output(crate::input::OutputId(1)),
            aero: None,
            under: None,
            fills: None,
            unready: 0,
        };
        revision_elements::<RecordingRenderer>(&revision, motion, &place, &mut painter, &mut ids)
    };
    let tint = |elements: &[UiElement<RecordingRenderer>]| {
        elements.iter().find_map(|e| match e {
            UiElement::Plane(p) => Some(p.effect().tint),
            _ => None,
        })
    };
    paint(&mut rig, &store, None);
    rig.pump();
    paint(&mut rig, &store, None);
    rig.upload_all(&mut store);
    assert_eq!(tint(&paint(&mut rig, &store, None)), Some([1.0; 4]));
    for alpha in [0xAA_u8, 0xC3, 0xF0, 0x00] {
        let faded = paint(&mut rig, &store, Some(&Faded(alpha)));
        assert!(
            rig.cache.take_requests().is_empty(),
            "asked again at {alpha:#04x}"
        );
        let a = f32::from(alpha) / 255.0;
        assert_eq!(tint(&faded), Some([a; 4]), "at {alpha:#04x}");
    }
    assert_eq!(rig.cache.usage().gpu_in_use.count, 1, "one raster");
}

/// Judgment-log 149.5 (the plan's D5): the painter draws the shapes' shadows for an output's
/// frames, none for a share of a window's frame (judgment-log 144.3), and for a window's
/// screenshot as the shot asks.
#[test]
fn the_painter_draws_shapes_shadows_for_outputs_and_shots_that_keep_them() {
    use crate::app::ui::text_cache::{ShotViewer, TextViewer};
    use crate::elements::ui::UiDraw;

    let mut rig: Rig<RecordingTexture> = Rig::new(TextCacheLimits::default());
    let store = RecordingStore::default();
    let mut draws_shadows = |viewer: TextViewer| {
        let painter = Painter {
            client_clip: None,
            texts: &mut rig.cache,
            store: &store,
            images: |_: &[u8]| -> Option<UiImage<RecordingTexture>> { None },
            icons: None,
            viewer,
            aero: None,
            under: None,
            fills: None,
            unready: 0,
        };
        painter.draws_shadows()
    };
    assert!(draws_shadows(TextViewer::Output(crate::input::OutputId(1))));
    assert!(!draws_shadows(TextViewer::Share(Scale120::ONE)));
    let shot = |shadows| TextViewer::Shot(ShotViewer { shot: 1, shadows });
    assert!(draws_shadows(shot(true)), "a shot that keeps them");
    assert!(!draws_shadows(shot(false)), "a shot without shadow");
}

/// A run compared with the want its holder has says what the want it makes would: every part
/// of it counts, and its color's alpha, which is no part of its raster (J-4798), does not.
#[test]
fn a_run_is_the_want_it_makes_alone() {
    use koke_ui::{FontFamily, GenericFamily, Overflow, TextAlign, TextPaint, TextSize};

    use crate::app::ui::text_cache::TextAsk;
    use crate::elements::ui::UiTextRun;

    let base = TextPaint {
        text: "kokeWM".into(),
        family: FontFamily::default(),
        size: 13.0,
        weight: 400,
        color: Color(0x1020_30FF),
        align: TextAlign::Start,
        overflow: Overflow::Ellipsis,
        measured: TextSize {
            width: 50.0,
            height: 16.0,
            baseline: 12.0,
        },
    };
    let with = |change: &dyn Fn(&mut TextPaint)| {
        let mut paint = base.clone();
        change(&mut paint);
        paint
    };
    let paints = [
        base.clone(),
        with(&|p| p.text = "kokeWN".into()),
        with(&|p| p.family = FontFamily::Generic(GenericFamily::Monospace)),
        with(&|p| p.family = FontFamily::Name("Noto Sans".into())),
        with(&|p| p.family = FontFamily::Name("Noto Serif".into())),
        with(&|p| {
            p.family = FontFamily::Name("Noto Serif".into());
            p.size = 14.0;
        }),
        with(&|p| {
            p.family = FontFamily::Name("Noto Serif".into());
            p.weight = 700;
        }),
        with(&|p| {
            p.family = FontFamily::Name("Noto Serif".into());
            p.overflow = Overflow::Clip;
        }),
        with(&|p| p.size = 14.0),
        with(&|p| p.weight = 700),
        with(&|p| p.overflow = Overflow::Clip),
        with(&|p| p.color = Color(0x1020_31FF)),
        with(&|p| p.color = Color(0x1020_3080)),
    ];
    let scale = |wire| Scale120::from_wire(wire).expect("a scale");
    let places = [
        (100.0, scale(120), 0),
        (101.0, scale(120), 0),
        (100.0, scale(180), 0),
        (100.0, scale(120), 2),
    ];
    let runs: Vec<UiTextRun<'_>> = paints
        .iter()
        .flat_map(|paint| {
            places.map(|(room, scale, subpixel_x)| UiTextRun {
                window: window(1),
                node: NodeId(3),
                paint,
                room,
                scale,
                subpixel_x,
            })
        })
        .collect();
    for run in &runs {
        assert!(run.is(&run.want()), "{run:?}");
        for other in &runs {
            let held = other.want();
            assert_eq!(run.is(&held), run.want() == held, "{run:?} of {held:?}");
        }
    }
    let translucent = UiTextRun {
        paint: paints.last().expect("the last"),
        ..runs[0]
    };
    assert!(translucent.is(&runs[0].want()), "the alpha is not its own");
}
