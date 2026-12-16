// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U10's row, K6's L2 against the emergency frame): the emergency frame's shape,
//! its hits without text, its draw reserve, and its insets against the default package's tree.

use std::sync::Arc;

use koke_policy::contract::ui::UiSlotKind;
use koke_policy::contract::{Command, FromPolicy};
use koke_policy::wire::Decoder;
use koke_time::{Clock as _, ManualClock, MonoTime};
use koke_ui::{
    Action, AtRest, Color, Combination, Fill, FixedAdvance, Hit, HitTable, Icon, Insets, Layout,
    LayoutInput, NodeId, PointerState, Role, Selection, Shadow, StateAtom, StateSet, TextMeasure,
    TextRun, TextSize, Tree, UiPoint, UiScene, WindowFacts, WindowSize, layout,
};

use super::{DRAW_OPS, INSETS, nodes, tree};
use crate::app::ui::atoms::WindowStates;
use crate::app::ui::entity::Shown;
use crate::app::ui::last_good::default_stage;
use crate::app::ui::layouts::{EntityKey, LayoutRunner};
use crate::app::ui::test_support::window;
use crate::app::ui::windows::{Configure, Mapped, UiWindows};

const FOCUSED: u8 = 1;
const MAXIMIZED: u8 = 2;

const SIZE: WindowSize = WindowSize {
    width: 640,
    height: 400,
};

/// A measure that gives every text no width (no shaped text: the text worker is behind).
struct NoText;

impl TextMeasure for NoText {
    fn measure(&self, _: &TextRun<'_>) -> TextSize {
        TextSize::default()
    }
}

fn laid(
    tree: &Tree,
    combination: u8,
    title: &str,
    measure: &dyn TextMeasure,
) -> (Selection, Layout) {
    let selection = Selection::new(tree, Combination(combination), &PointerState::default());
    let facts = WindowFacts {
        title,
        ..WindowFacts::default()
    };
    let laid = layout(&LayoutInput::new(tree, &selection, &facts, SIZE, measure));
    (selection, laid)
}

fn hits(tree: &Tree, combination: u8, title: &str, measure: &dyn TextMeasure) -> HitTable {
    let (selection, laid) = laid(tree, combination, title, measure);
    HitTable::new(tree, &selection, &laid)
}

/// The default package's declaration as kokeWM takes it: the wire fixture 3, which the C#
/// default package writes byte for byte (K6, C-49).
pub(crate) fn default_package() -> koke_policy::contract::ui::UiDecoration {
    let mut decoder = Decoder::default();
    decoder.push(include_bytes!(
        "../../../../../../proto/kokewm/policy/v1/testdata/tier3/ui-declare-default.frames"
    ));
    while let Some(message) = decoder.next_message::<FromPolicy>().expect("a frame") {
        let FromPolicy::Commands(commands) = message else {
            continue;
        };
        for command in commands {
            if let Command::UiDeclare(declare) = command
                && let Some(UiSlotKind::Decoration(decoration)) = declare.kind
            {
                return decoration;
            }
        }
    }
    panic!("the fixture declares the default package's decoration")
}

fn default_tree() -> Arc<Tree> {
    Arc::new(crate::app::ui::convert::tree(&default_package()).expect("a tree"))
}

#[test]
fn the_emergency_frame_has_the_default_package_s_shape_without_transitions() {
    let tree = tree();
    assert_eq!(tree.len(), 8, "4.5's seven nodes, the maximize pair as two");
    assert_eq!(tree.space().combinations(), 4, "focused and maximized");
    for c in 0..4 {
        assert_eq!(tree.insets(Combination(c)), INSETS);
        let selection = Selection::new(&tree, Combination(c), &PointerState::default());
        let present = |id| selection.get(id).is_some_and(|s| s.present);
        assert_eq!(present(nodes::MAXIMIZE), c & MAXIMIZED == 0);
        assert_eq!(present(nodes::RESTORE), c & MAXIMIZED != 0);
        assert!(present(nodes::CLOSE) && present(nodes::MINIMIZE) && present(nodes::TEXT));
        let fill = &selection.get(nodes::FRAME).expect("the frame").style.fill;
        let want = if c & FOCUSED != 0 {
            0x2222_22AA
        } else {
            0x3333_33DD
        };
        assert!(
            matches!(fill, Some(Fill::Solid(color)) if color.0 == want),
            "combination {c}: {fill:?}"
        );
    }
    assert_eq!(
        INSETS,
        Insets {
            top: 28,
            right: 3,
            bottom: 3,
            left: 3
        }
    );
    for visit in tree.walk() {
        let node = visit.node;
        assert!(
            node.animation.is_none()
                && node.animations.is_empty()
                && node.motion.is_none()
                && node.bindings.is_empty()
                && node.style.backdrop.is_none()
                && node.style.blend.is_none()
                && node
                    .style
                    .fill
                    .as_ref()
                    .is_none_or(|f| matches!(f, Fill::Solid(_))),
            "node {:?} shows its changes at once and paints no glass, gradient, image or blend",
            node.id
        );
    }
    let icon = |id| match tree.node(id).map(|n| &n.content) {
        Some(koke_ui::Content::Icon(icon)) => Some(*icon),
        _ => None,
    };
    assert_eq!(icon(nodes::RESTORE), Some(Icon::Restore));
    assert_eq!(icon(nodes::MAXIMIZE), Some(Icon::Maximize));
}

/// m6-plan U6: Wayfire's look (m4-plan E6 and E7, as the theme drew it): square corners;
/// each button a grey disc in a black ring of a logical px with its glyph black and faint,
/// the disc lighter hovered and darker pressed; the frame casts winshadows' shadow, unless
/// the window is maximized (it floats no more).
#[test]
fn the_emergency_frame_has_wayfire_s_look() {
    let tree = tree();
    let shadow = Shadow {
        color: Color(0x0000_0070),
        radius: 60.0,
        offset_x: 0.0,
        offset_y: 5.0,
        spread: 0.0,
        blend: Some(koke_ui::Blend::Normal),
    };
    let buttons = [
        nodes::MINIMIZE,
        nodes::MAXIMIZE,
        nodes::RESTORE,
        nodes::CLOSE,
    ];
    for c in 0..4 {
        for pointer in [
            PointerState::default(),
            PointerState {
                hovered: vec![nodes::FRAME, nodes::TITLE, nodes::CLOSE],
                pressed: Vec::new(),
            },
            PointerState {
                hovered: vec![nodes::FRAME, nodes::TITLE, nodes::CLOSE],
                pressed: vec![nodes::FRAME, nodes::TITLE, nodes::CLOSE],
            },
        ] {
            let selection = Selection::new(&tree, Combination(c), &pointer);
            let frame = &selection.get(nodes::FRAME).expect("the frame").style;
            assert_eq!(frame.corner_radius, 0.0, "square corners");
            let want = if c & MAXIMIZED == 0 {
                vec![shadow]
            } else {
                Vec::new()
            };
            assert_eq!(frame.shadows, want, "{c}");
            for id in buttons {
                let Some(node) = selection.get(id).filter(|s| s.present) else {
                    continue;
                };
                let style = &node.style;
                let disc = if pointer.pressed.contains(&id) {
                    0x6666_6C7A
                } else if pointer.hovered.contains(&id) {
                    0xBBBB_C27A
                } else {
                    0x9999_A15C
                };
                assert_eq!(style.fill, Some(Fill::Solid(Color(disc))), "{id:?} in {c}");
                assert_eq!(style.corner_radius, 17.5 / 2.0, "a disc");
                assert_eq!(style.border_width, 1.0);
                assert_eq!(style.border_color, Color(0x0000_0045));
                assert_eq!(style.color, Color(0x0000_0022), "the glyph");
            }
        }
    }
}

#[test]
fn the_emergency_frame_s_moves_closes_and_resizes_need_no_text() {
    let tree = tree();
    let long = "a title much longer than the window is wide, ".repeat(8);
    for c in 0..4 {
        let shaped = hits(&tree, c, &long, &FixedAdvance::default());
        let bare = hits(&tree, c, &long, &NoText);
        let close = laid(&tree, c, "", &NoText)
            .1
            .get(nodes::CLOSE)
            .expect("laid out")
            .frame;
        assert!(
            close.right() <= f64::from(SIZE.width + INSETS.left + INSETS.right),
            "a long title leaves the buttons in the window: {close:?}"
        );
        let center = UiPoint::new(
            close.left() + close.width() / 2.0,
            close.top() + close.height() / 2.0,
        );
        for table in [&shaped, &bare] {
            assert!(matches!(
                table.at(center),
                Some(Hit::Decoration {
                    action: Action::Role {
                        role: Role::Close,
                        ..
                    },
                    ..
                })
            ));
            assert!(matches!(
                table.at(UiPoint::new(40.0, 15.0)),
                Some(Hit::Decoration {
                    action: Action::Role {
                        role: Role::Title,
                        ..
                    },
                    ..
                })
            ));
            assert!(matches!(
                table.at(UiPoint::new(1.0, 200.0)),
                Some(Hit::Decoration {
                    action: Action::Resize { .. },
                    ..
                })
            ));
            assert_eq!(table.at(UiPoint::new(300.0, 200.0)), Some(Hit::ClientArea));
        }
    }
    default_stage::holds(&tree).expect("it would pass as the default stage");
}

#[test]
fn the_emergency_frame_draws_within_its_reserve() {
    let tree = tree();
    for c in 0..4 {
        let (selection, laid) = laid(&tree, c, "a title", &FixedAdvance::default());
        let states = StateSet::of(
            [
                (c & FOCUSED != 0).then_some(StateAtom::Focused),
                (c & MAXIMIZED != 0).then_some(StateAtom::Maximized),
            ]
            .into_iter()
            .flatten(),
        );
        let facts = WindowFacts {
            states,
            title: "a title",
            app_id: "",
        };
        let scene = UiScene::new(&tree, &selection, &laid, &facts, &AtRest);
        assert!(
            !scene.items().is_empty() && scene.items().len() <= DRAW_OPS,
            "{} items",
            scene.items().len()
        );
    }
}

/// A layout worker never used: every tree here lays out in the frame.
struct InFrame;

impl LayoutRunner for InFrame {
    fn request(
        &self,
        _: EntityKey,
        _: u64,
        _: crate::app::ui::layouts::job::RevisionJob,
    ) -> Result<(), koke_ui::LayoutWorkerError> {
        panic!("the trees here lay out in the frame")
    }

    fn release(&self, _: &EntityKey) {}

    fn cancel(&self, _: &EntityKey) {}

    fn poll(
        &self,
    ) -> Vec<koke_ui::LayoutDone<EntityKey, crate::app::ui::layouts::job::BuiltRevision>> {
        Vec::new()
    }
}

/// K6's L2 against the emergency frame (C-49; ADR-031 decision 43): the emergency frame and
/// the default package's tree have the same insets in every combination, so a window that
/// goes from one to the other asks for no configure, maximized or not.
#[test]
fn the_emergency_frame_and_the_default_tree_share_insets() {
    let default = default_tree();
    let emergency = tree();
    assert_eq!(
        default.space().combinations(),
        emergency.space().combinations()
    );
    for c in 0..4 {
        assert_eq!(default.insets(Combination(c)), INSETS, "combination {c}");
        assert_eq!(emergency.insets(Combination(c)), INSETS, "combination {c}");
    }
    assert_eq!(
        Shown::Emergency.insets(),
        INSETS,
        "the windows' emergency frame"
    );

    let clock = ManualClock::new(MonoTime::from_since_origin(std::time::Duration::from_secs(
        1,
    )));
    let mut ui = UiWindows::<u32>::default();
    let mapped = |states| Mapped {
        app_id: "foot",
        title: "t",
        dialog: false,
        xwayland: false,
        decorated: true,
        size: SIZE,
        states,
        insets: INSETS,
    };
    ui.map(window(1), &mapped(WindowStates::default()));
    let maximized = WindowStates {
        maximized: true,
        ..WindowStates::default()
    };
    ui.map(window(2), &mapped(WindowStates::default()));
    assert_eq!(ui.insets_for(window(2), maximized, true), INSETS);
    ui.configure(
        window(2),
        Configure {
            states: maximized,
            decorated: true,
            size: SIZE,
            serial: 7,
        },
        clock.now(),
    );
    ui.committed(window(2), 7);
    let ran = ui.run(&clock, &InFrame, &FixedAdvance::default());
    assert_eq!(ran.configures, []);
    for n in [1, 2] {
        assert!(matches!(ui.shown(window(n)), Some(Shown::Emergency)));
    }

    ui.set_own(Some(Arc::clone(&default)));
    let ran = ui.run(&clock, &InFrame, &FixedAdvance::default());
    assert_eq!(ran.published, [window(1), window(2)]);
    assert_eq!(
        ran.configures,
        [],
        "the default tree keeps the frame's insets"
    );
    for n in [1, 2] {
        assert!(matches!(
            ui.shown(window(n)),
            Some(Shown::Decorated { declared: None, .. })
        ));
        assert_eq!(ui.insets(window(n)), INSETS);
    }

    ui.set_own(None);
    let ran = ui.run(&clock, &InFrame, &FixedAdvance::default());
    assert_eq!(ran.configures, [], "and back");
    assert!(matches!(ui.shown(window(1)), Some(Shown::Emergency)));
}

/// m6-plan U6 (K6's L2 against the emergency frame): the default package's tree and the
/// emergency frame are one shape with one look: node for node in the same order, the same
/// roles, contents and presence, and the same styles in every combination, plain, hovered
/// and pressed; only the default package's changes take its 100 ms.
#[test]
fn the_default_tree_and_the_emergency_frame_look_alike() {
    let default = default_tree();
    let emergency = tree();
    let pairs: Vec<_> = default.walk().zip(emergency.walk()).collect();
    assert_eq!(pairs.len(), emergency.len());
    assert_eq!(default.len(), emergency.len());
    for (d, e) in &pairs {
        assert_eq!(d.node.role, e.node.role, "{:?}", e.node.id);
        assert_eq!(d.node.content, e.node.content, "{:?}", e.node.id);
        assert_eq!(d.node.present, e.node.present, "{:?}", e.node.id);
    }
    let close = pairs
        .iter()
        .position(|(_, e)| e.node.id == nodes::CLOSE)
        .expect("the close button");
    let d_path: Vec<NodeId> = [0, 1, close].map(|i| pairs[i].0.node.id).to_vec();
    let e_path: Vec<NodeId> = [0, 1, close].map(|i| pairs[i].1.node.id).to_vec();
    for c in 0..4 {
        for (hovered, pressed) in [(false, false), (true, false), (true, true)] {
            let pointer = |path: &Vec<NodeId>| PointerState {
                hovered: if hovered { path.clone() } else { Vec::new() },
                pressed: if pressed { path.clone() } else { Vec::new() },
            };
            let ds = Selection::new(&default, Combination(c), &pointer(&d_path));
            let es = Selection::new(&emergency, Combination(c), &pointer(&e_path));
            for (d, e) in &pairs {
                let (d, e) = (ds.get(d.node.id), es.get(e.node.id));
                assert_eq!(
                    d.map(|s| (s.style, s.present)),
                    e.map(|s| (s.style, s.present)),
                    "combination {c}, hovered {hovered}, pressed {pressed}"
                );
            }
        }
    }
}
