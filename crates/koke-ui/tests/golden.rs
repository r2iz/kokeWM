// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the text goldens of a window's decoration (m6-plan 3.49, 6.2; ADR-031 decision 29),
//! in `tests/golden/`. `KOKE_UI_BLESS=1` writes them again (look at the diff before keeping
//! it).
//!
//! The layout's golden of the 5 scales (m6-plan U2) prints each laid-out box snapped to an
//! output's pixels at 1.0, 1.25, 1.5, 1.75 and 2.0, each edge on its own (ADR-012), the
//! decorated box's origin at a whole logical px: the layout itself is of logical px and the
//! same at every scale (its text is measured once, in logical px).

mod common;

use std::path::PathBuf;

use common::{CLOSE, FOCUSED, FOCUSED_MAXIMIZED, UNFOCUSED};
use koke_ui::{
    Align, AtRest, Atom, Combination, Content, Direction, FixedAdvance, HitTable, Layout,
    LayoutInput, Length, Mask, Node, NodeId, Paint, Part, PointerState, Selection, StateAtom,
    StateSet, StateSpace, Style, Text, Tree, UiScene, WindowFacts, WindowSize, describe, layout,
};

fn golden(name: &str, text: &str) {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "golden", name]
        .iter()
        .collect();
    if std::env::var_os("KOKE_UI_BLESS").is_some() {
        std::fs::write(&path, text).expect("the golden is written");
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (KOKE_UI_BLESS=1 writes it)", path.display()));
    assert!(want == text, "{} differs:\n{text}", path.display());
}

fn described(
    tree: &Tree,
    combination: u8,
    pointer: &PointerState,
    title: &str,
) -> (String, Layout) {
    let facts = WindowFacts {
        title,
        app_id: "foot",
        ..WindowFacts::default()
    };
    let selection = Selection::new(tree, Combination(combination), pointer);
    let input = LayoutInput::new(
        tree,
        &selection,
        &facts,
        WindowSize {
            width: 640,
            height: 400,
        },
        &FixedAdvance::default(),
    );
    let layout = layout(&input);
    let hits = HitTable::new(tree, &selection, &layout);
    let scene = UiScene::new(tree, &selection, &layout, &facts, &AtRest);
    (
        describe(tree, &selection, &layout, &hits, &scene, &facts),
        layout,
    )
}

#[test]
fn the_wf_decoration_focused() {
    let (text, _) = described(
        &common::wf_tree(),
        FOCUSED,
        &PointerState::default(),
        "kokeWM",
    );
    golden("wf-focused.txt", &text);
}

#[test]
fn a_window_app_icon_takes_its_styled_space_only_when_present() {
    let mut icon = Node::new(3, Content::WindowAppIcon).with_style(Style {
        width: Some(Length::Px(16.0)),
        height: Some(Length::Px(14.0)),
        ..Style::default()
    });
    icon.present = Some(Mask::of([1]));
    let row = Node::boxed(
        2,
        vec![
            icon,
            Node::new(4, Content::WindowAppIcon),
            Node::new(5, Content::Text(Text::WindowTitle)),
        ],
    )
    .with_style(Style {
        direction: Some(Direction::Row),
        align_items: Some(Align::Center),
        height: Some(Length::Px(24.0)),
        gap: Some(4.0),
        ..Style::default()
    });
    let mut decoration = common::decoration(common::around_client(1, vec![row]));
    decoration.root.style.direction = Some(Direction::Column);
    decoration.space = StateSpace {
        atoms: vec![Atom::State(StateAtom::HasIcon)],
    };
    let tree = Tree::new(decoration).unwrap();
    assert!(tree.image_keys().is_empty());

    let [without, with] = [false, true].map(|available| {
        let mut states = StateSet::default();
        states.set(StateAtom::HasIcon, available);
        let facts = WindowFacts {
            states,
            title: "Title",
            ..WindowFacts::default()
        };
        let combination = tree.decoration().space.combination(&facts);
        assert_eq!(combination, Combination(u8::from(available)));
        let selection = Selection::new(&tree, combination, &PointerState::default());
        let input = LayoutInput::new(
            &tree,
            &selection,
            &facts,
            WindowSize {
                width: 200,
                height: 100,
            },
            &FixedAdvance::default(),
        );
        let layout = layout(&input);
        let icon = layout.get(NodeId(3));
        assert_eq!(
            icon.map(|n| (n.frame.width(), n.frame.height())),
            available.then_some((16.0, 14.0))
        );
        let unstyled = layout.get(NodeId(4)).unwrap().frame;
        assert_eq!((unstyled.width(), unstyled.height()), (0.0, 0.0));
        assert_eq!(
            layout.get(NodeId(5)).unwrap().frame.left(),
            if available { 24.0 } else { 4.0 }
        );

        let scene = UiScene::new(&tree, &selection, &layout, &facts, &AtRest);
        let paint = scene.items().iter().find(|item| item.node == NodeId(3));
        assert_eq!(
            paint.map(|item| (item.part, &item.paint, item.frame)),
            icon.map(|n| (Part::Content, &Paint::WindowAppIcon, n.frame))
        );
        let hits = HitTable::new(&tree, &selection, &layout);
        let description = describe(&tree, &selection, &layout, &hits, &scene, &facts);
        assert!(description.contains(if available {
            "3 window-app-icon "
        } else {
            "3 window-app-icon absent\n"
        }));
        assert_eq!(
            description.contains("3 content window-app-icon "),
            available
        );
        layout
    });
    assert_eq!(with.client(), without.client());
    let added = with.flip_from(&without);
    assert_eq!(added.appeared, [NodeId(3)]);
    assert!(added.moved.iter().any(|node| node.id == NodeId(5)));
    assert_eq!(
        without.flip_from(&with).left,
        [*with.get(NodeId(3)).unwrap()]
    );
}

#[test]
fn the_wf_decoration_unfocused_and_maximized_with_the_close_button_hovered() {
    let mut d = common::wf_decoration();
    d.root.children[0].children[4].hover = koke_ui::Style {
        color: Some(koke_ui::Color(0xFF55_55FF)),
        ..koke_ui::Style::default()
    };
    let tree = Tree::new(d).unwrap();
    let pointer = PointerState {
        hovered: vec![common::OUTER, common::BAR, CLOSE],
        pressed: Vec::new(),
    };
    let (text, _) = described(&tree, UNFOCUSED | 2, &pointer, "端末 — kokeWM");
    golden("wf-unfocused-maximized-hover.txt", &text);
    let (focused, _) = described(&tree, FOCUSED_MAXIMIZED, &pointer, "端末 — kokeWM");
    assert_ne!(focused, text);
}

#[test]
fn the_wf_layout_at_five_scales() {
    let (_, layout) = described(
        &common::wf_tree(),
        FOCUSED,
        &PointerState::default(),
        "kokeWM",
    );
    let mut out = String::new();
    // The decorated box at (13, 7) logical px of its output.
    let (ox, oy) = (13.0, 7.0);
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        out += &format!("scale {scale}\n");
        let snap = |v: f64| (v * scale).round() as i64;
        for laid in layout.nodes() {
            let f = laid.frame;
            let (l, t) = (snap(ox + f.left()), snap(oy + f.top()));
            let (r, b) = (snap(ox + f.right()), snap(oy + f.bottom()));
            out += &format!("  {} {l},{t} {}x{}\n", laid.id.0, r - l, b - t);
        }
    }
    golden("wf-layout-scales.txt", &out);
}

/// m8-plan 3.1: the WF decoration with text shadows: a glow (ADD) of the root's that the
/// title inherits, a label's own drop and outline over it, a label of none (present and
/// empty); the icons and the client area draw none.
#[test]
fn the_wf_decoration_with_text_shadows() {
    use koke_ui::{Blend, Color, Content, Node, Style, Text, TextShadow};
    let shadow = |color: u32, radius: f32, offset_y: f32, spread: f32, blend| TextShadow {
        color: Color(color),
        radius,
        offset_x: 0.0,
        offset_y,
        spread,
        blend,
    };
    let label = |id: u32, text: &str, shadows: Vec<TextShadow>| {
        Node::new(id, Content::Text(Text::Literal(text.into()))).with_style(Style {
            text_shadows: Some(shadows),
            ..Style::default()
        })
    };
    let mut d = common::wf_decoration();
    d.root.style.text_shadows = Some(vec![shadow(0xFFFF_FF80, 8.0, 0.0, 0.0, Some(Blend::Add))]);
    let bar = &mut d.root.children[0];
    bar.children.insert(
        1,
        label(
            9,
            "label",
            vec![
                shadow(0x0000_0066, 3.0, 1.0, 0.0, None),
                shadow(0x0000_00FF, 0.0, 0.0, 1.5, None),
            ],
        ),
    );
    bar.children.insert(2, label(10, "none", Vec::new()));
    let tree = Tree::new(d).unwrap();
    let (text, _) = described(&tree, FOCUSED, &PointerState::default(), "kokeWM");
    golden("text-shadows.txt", &text);
}
