// SPDX-License-Identifier: GPL-3.0-or-later

use koke_ui::{
    Action, Animator, AtRest, Atom, Case, Combination, Content, Decoration, Direction, Edges,
    FixedAdvance, Hit, HitTable, Insets, Layout, LayoutInput, Length, Look, Mask, Node, NodeId,
    PointerState, Role, Selection, Sides, StateAtom, StateSpace, Style, Tree, UiPoint, UiRect,
    UiScene, Vec2, WindowFacts, WindowSize, client_contains, describe, layout,
};

const FRAME: NodeId = NodeId(1);
const CLIENT: NodeId = NodeId(3);
const INNER: NodeId = NodeId(4);

fn decoration(radius: f32, insets: Insets, title_height: u32, client_radius: f32) -> Decoration {
    let mut children = Vec::new();
    if title_height != 0 {
        children.push(Node::boxed(2, vec![]).with_style(Style {
            height: Some(Length::Px(title_height as f32)),
            shrink: Some(0.0),
            ..Style::default()
        }));
    }
    children.push(Node::new(CLIENT.0, Content::ClientArea).with_style(Style {
        corner_radius: Some(client_radius),
        ..Style::default()
    }));
    let mut root = Node::boxed(FRAME.0, children)
        .with_role(Role::ResizeEdge)
        .with_style(Style {
            corner_radius: Some(radius),
            direction: Some(Direction::Column),
            padding: Some(Sides {
                top: (insets.top - title_height) as f32,
                right: insets.right as f32,
                bottom: insets.bottom as f32,
                left: insets.left as f32,
            }),
            ..Style::default()
        });
    root.cases = vec![Case {
        when: Mask::of([1]),
        style: Style {
            corner_radius: Some(0.0),
            ..Style::default()
        },
    }];
    Decoration {
        insets,
        space: StateSpace {
            atoms: vec![Atom::State(StateAtom::Maximized)],
        },
        root,
        ..Decoration::default()
    }
}

fn titled_insets(edge: u32) -> Insets {
    Insets {
        top: edge + 32,
        ..Insets::all(edge)
    }
}

struct Window {
    tree: Tree,
    selection: Selection,
    layout: Layout,
}

impl Window {
    fn new(decoration: Decoration, state: u8, width: u32, height: u32) -> Self {
        let tree = Tree::new(decoration).unwrap();
        let selection = Selection::new(&tree, Combination(state), &PointerState::default());
        let layout = layout(&LayoutInput::new(
            &tree,
            &selection,
            &WindowFacts::default(),
            WindowSize { width, height },
            &FixedAdvance::default(),
        ));
        Self {
            tree,
            selection,
            layout,
        }
    }

    fn scene(&self, animator: &dyn Animator) -> UiScene {
        UiScene::new(
            &self.tree,
            &self.selection,
            &self.layout,
            &WindowFacts::default(),
            animator,
        )
    }

    fn hits(&self) -> HitTable {
        HitTable::new(&self.tree, &self.selection, &self.layout)
    }

    fn describe(&self, scene: &UiScene) -> String {
        describe(
            &self.tree,
            &self.selection,
            &self.layout,
            &self.hits(),
            scene,
            &WindowFacts::default(),
        )
    }
}

struct Sample<F>(NodeId, F);

impl<F: Fn(&mut Look)> Animator for Sample<F> {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        (node == self.0).then(|| {
            let mut look = target.clone();
            self.1(&mut look);
            look
        })
    }
}

#[test]
fn desktop_theme_frames_round_only_the_lower_client_corners() {
    for (theme, radius, edge, expected) in [
        ("Windows 11", 8.0, 1, 7.0),
        ("macOS Big Sur", 10.0, 1, 9.0),
        ("macOS Tahoe", 18.0, 1, 17.0),
        ("Windows 7 Aero", 6.0, 8, 0.0),
    ] {
        let window = Window::new(decoration(radius, titled_insets(edge), 32, 0.0), 0, 100, 80);
        assert_eq!(
            window.scene(&AtRest).client_radii(),
            [0.0, 0.0, expected, expected],
            "{theme}"
        );
    }
}

#[test]
fn the_scene_uses_sampled_frames_and_radii_during_maximize() {
    let window = Window::new(decoration(8.0, titled_insets(1), 32, 0.0), 1, 100, 80);
    assert_eq!(window.scene(&AtRest).client_radii(), [0.0; 4]);
    for (frame_radius, expected) in [(8.0, 7.0), (4.0, 3.0), (0.0, 0.0)] {
        let sample = Sample(FRAME, |look: &mut Look| look.corner_radius = frame_radius);
        assert_eq!(
            window.scene(&sample).client_radii(),
            [0.0, 0.0, expected, expected]
        );
    }
    let sample = Sample(FRAME, |look: &mut Look| {
        look.corner_radius = 8.0;
        look.frame =
            UiRect::from_edges(-2.0, 0.0, look.frame.right(), look.frame.bottom()).unwrap();
    });
    assert_eq!(window.scene(&sample).client_radii(), [0.0, 0.0, 7.0, 5.0]);
    let sample = Sample(CLIENT, |look: &mut Look| look.corner_radius = 2.0);
    assert_eq!(window.scene(&sample).client_radii(), [2.0; 4]);
    assert_eq!(
        window.hits().at(UiPoint::new(1.0, 33.0)),
        Some(Hit::ClientArea)
    );
}

#[test]
fn the_scene_exposes_the_sampled_client_box_with_its_radii() {
    let window = Window::new(decoration(0.0, Insets::all(1), 0, 0.0), 0, 100, 80);
    let frame = UiRect::from_edges(3.0, 6.0, 23.0, 16.0).unwrap();
    let sample = Sample(CLIENT, |look: &mut Look| {
        look.frame = frame;
        look.corner_radius = 12.0;
        look.rotation = 45.0;
    });
    let scene = window.scene(&sample);
    let (clip, radii) = scene.client_clip();
    assert_eq!((clip, radii), (frame, [5.0; 4]));
    assert!(client_contains(clip, radii, UiPoint::new(8.0, 6.0)));
    assert!(!client_contains(clip, radii, UiPoint::new(4.0, 7.0)));
    assert!(!client_contains(clip, radii, UiPoint::new(8.0, 16.0)));
    assert_eq!(scene.client_radii(), [5.0; 4]);
    assert_eq!(scene.client(), window.layout.client());
    let golden = window.describe(&scene);
    assert!(
        golden.contains("client clip 3,6 20x10 radii [5,5,5,5]"),
        "{golden}"
    );
    let square = Sample(CLIENT, |look: &mut Look| look.frame = frame);
    assert_eq!(
        window.describe(&window.scene(&square)),
        window.describe(&window.scene(&AtRest)),
    );
    assert_eq!(
        window.hits().at(UiPoint::new(1.0, 1.0)),
        Some(Hit::ClientArea)
    );
}

#[test]
fn inset_distances_and_explicit_radius_are_combined_at_each_corner() {
    let insets = Insets {
        top: 3,
        right: 2,
        ..Insets::all(1)
    };
    let window = Window::new(decoration(8.0, insets, 0, 0.0), 0, 100, 80);
    assert_eq!(window.scene(&AtRest).client_radii(), [5.0, 5.0, 6.0, 7.0]);

    let window = Window::new(decoration(8.0, titled_insets(1), 32, 2.0), 0, 100, 80);
    assert_eq!(window.scene(&AtRest).client_radii(), [2.0, 2.0, 7.0, 7.0]);
}

#[test]
fn small_client_rectangles_fit_each_corner_like_the_renderer() {
    let window = Window::new(decoration(8.0, titled_insets(1), 32, 2.0), 0, 10, 5);
    assert_eq!(window.scene(&AtRest).client_radii(), [2.0, 2.0, 2.5, 2.5]);
    let (frame, radii) = window.scene(&AtRest).client_clip();
    let hits = window.hits();
    let top_left = UiPoint::new(1.5, 33.5);
    let bottom_left = UiPoint::new(1.9, 37.1);
    assert!(matches!(
        hits.at(top_left),
        Some(Hit::Decoration { node: FRAME, .. })
    ));
    assert_eq!(hits.at(bottom_left), Some(Hit::ClientArea));
    assert!(!client_contains(frame, radii, top_left));
    assert!(client_contains(frame, radii, bottom_left));
}

#[test]
fn static_hits_use_the_rendered_precision_at_a_fractional_corner_boundary() {
    let insets = Insets {
        left: 1,
        ..Insets::default()
    };
    let mut theme = decoration(0.0, insets, 0, 0.0);
    theme.root.style.padding = None;
    theme.root.children = vec![
        Node::boxed(INNER.0, std::mem::take(&mut theme.root.children)).with_style(Style {
            height: Some(Length::Px(80.0)),
            corner_radius: Some(2.5),
            margin: Some(Sides {
                left: 0.999_999_94,
                ..Sides::default()
            }),
            ..Style::default()
        }),
    ];
    let window = Window::new(theme, 0, 100, 80);
    let (frame, radii) = window.scene(&AtRest).client_clip();
    let point = UiPoint::new(1.732_233_04, 0.732_233_04);
    assert_eq!(radii[0], 2.5);
    assert!(!client_contains(frame, radii, point));
    assert_ne!(window.hits().at(point), Some(Hit::ClientArea));
}

#[test]
fn all_ancestors_contribute_and_unusable_rounding_is_skipped() {
    let mut theme = decoration(8.0, Insets::all(1), 0, 0.0);
    theme.root.style.padding = None;
    theme.root.children = vec![
        Node::boxed(INNER.0, std::mem::take(&mut theme.root.children)).with_style(Style {
            height: Some(Length::Px(82.0)),
            corner_radius: Some(10.0),
            ..Style::default()
        }),
    ];
    let window = Window::new(theme, 0, 100, 80);
    assert_eq!(window.scene(&AtRest).client_radii(), [9.0; 4]);

    let shifted = Sample(INNER, |look: &mut Look| look.offset.x = -1.0);
    assert_eq!(window.scene(&shifted).client_radii(), [8.0, 9.0, 9.0, 8.0]);
    let scaled = Sample(INNER, |look: &mut Look| {
        look.scale = Vec2 { x: 2.0, y: 2.0 }
    });
    assert_eq!(window.scene(&scaled).client_radii(), [7.0; 4]);
    let rotated = Sample(INNER, |look: &mut Look| look.rotation = 30.0);
    assert_eq!(window.scene(&rotated).client_radii(), [7.0; 4]);
    let stretched = Sample(INNER, |look: &mut Look| look.scale.x = 2.0);
    assert_eq!(window.scene(&stretched).client_radii(), [7.0; 4]);
    let hidden = Sample(INNER, |look: &mut Look| look.scale.x = 0.0);
    assert_eq!(window.scene(&hidden).client_radii(), [7.0; 4]);
    let invalid = Sample(INNER, |look: &mut Look| look.offset.x = f32::NAN);
    assert_eq!(window.scene(&invalid).client_radii(), [7.0; 4]);
    let invalid = Sample(INNER, |look: &mut Look| look.corner_radius = f32::INFINITY);
    assert_eq!(window.scene(&invalid).client_radii(), [7.0; 4]);
}

#[test]
fn the_windows_11_client_cuts_route_hits_to_resize_edges() {
    let window = Window::new(decoration(8.0, titled_insets(1), 32, 0.0), 0, 100, 80);
    let table = window.hits();
    for (x, left, right) in [(1.25, true, false), (100.75, false, true)] {
        let point = UiPoint::new(x, 112.75);
        assert_eq!(
            table.at(point),
            Some(Hit::Decoration {
                node: FRAME,
                action: Action::Resize {
                    edges: Edges {
                        left,
                        right,
                        bottom: true,
                        ..Edges::default()
                    },
                    node: FRAME,
                },
            })
        );
        assert_eq!(table.hovered_at(point), [FRAME]);
        assert_eq!(table.at(UiPoint::new(x, 33.0)), Some(Hit::ClientArea));
    }
    for x in [4.0, 98.0] {
        assert_eq!(table.at(UiPoint::new(x, 110.0)), Some(Hit::ClientArea));
    }
    assert_eq!(table.at(UiPoint::new(0.25, 113.25)), None);

    let golden = window.describe(&window.scene(&AtRest));
    assert!(golden.contains("r[0,0,7,7] client-area"), "{golden}");
    assert!(
        golden.contains("# scene\nclient clip 1,33 100x80 radii [0,0,7,7]\n"),
        "{golden}"
    );
}

/// UB4-4: where the drawn client leaves out a point its box has (a maximized window's corner
/// radius springing back to 0, the target's client area square), the point hits what a cut-out
/// corner there would: the frame's resize band, else the frame behind the client area.
#[test]
fn a_point_the_drawn_client_leaves_out_hits_what_is_behind_the_client_area() {
    let window = Window::new(decoration(8.0, titled_insets(1), 32, 0.0), 1, 100, 80);
    let table = window.hits();
    let corner = UiPoint::new(1.25, 112.75);
    assert_eq!(table.at(corner), Some(Hit::ClientArea));
    assert_eq!(
        table.cutout_at(corner),
        Some(Hit::Decoration {
            node: FRAME,
            action: Action::Resize {
                edges: Edges {
                    left: true,
                    bottom: true,
                    ..Edges::default()
                },
                node: FRAME,
            },
        })
    );
    assert_eq!(
        table.cutout_at(UiPoint::new(50.0, 70.0)),
        Some(Hit::Decoration {
            node: FRAME,
            action: Action::None,
        })
    );
    // The hover follows the same hit (W8 B5: the UI's hover, press and release take the
    // seat's hit there).
    assert_eq!(table.hovered_at(corner), Vec::<NodeId>::new());
    assert_eq!(table.cutout_hovered_at(corner), [FRAME]);
}

#[test]
fn a_corner_cutout_keeps_the_paint_order_of_intervening_regions() {
    let mut theme = decoration(8.0, titled_insets(1), 32, 0.0);
    theme.root.children.insert(
        1,
        Node::boxed(INNER.0, vec![])
            .with_role(Role::Custom)
            .with_style(Style {
                width: Some(Length::Px(4.0)),
                height: Some(Length::Px(4.0)),
                margin: Some(Sides {
                    top: 77.0,
                    ..Sides::default()
                }),
                shrink: Some(0.0),
                ..Style::default()
            }),
    );
    let window = Window::new(theme, 0, 100, 80);
    assert_eq!(
        window.hits().at(UiPoint::new(1.25, 112.75)),
        Some(Hit::Decoration {
            node: INNER,
            action: Action::Role {
                role: Role::Custom,
                node: INNER,
            },
        })
    );
}

#[test]
fn a_corner_cutout_passes_through_a_passive_ancestor_to_the_resize_band() {
    let custom = NodeId(5);
    let mut theme = decoration(8.0, titled_insets(1), 32, 0.0);
    let client = theme.root.children.pop().unwrap();
    let button = Node::boxed(custom.0, vec![])
        .with_role(Role::Custom)
        .with_style(Style {
            width: Some(Length::Px(4.0)),
            height: Some(Length::Px(4.0)),
            margin: Some(Sides {
                top: 77.0,
                left: 96.0,
                ..Sides::default()
            }),
            shrink: Some(0.0),
            ..Style::default()
        });
    theme.root.children.push(
        Node::boxed(INNER.0, vec![button, client]).with_style(Style {
            direction: Some(Direction::Column),
            height: Some(Length::Px(80.0)),
            shrink: Some(0.0),
            ..Style::default()
        }),
    );

    let hits = Window::new(theme.clone(), 0, 100, 80).hits();
    let left = UiPoint::new(1.25, 112.75);
    assert_eq!(
        hits.at(left),
        Some(Hit::Decoration {
            node: FRAME,
            action: Action::Resize {
                edges: Edges {
                    left: true,
                    bottom: true,
                    ..Edges::default()
                },
                node: FRAME,
            },
        }),
    );
    assert_eq!(hits.hovered_at(left), [FRAME]);
    let right = UiPoint::new(100.75, 112.75);
    assert_eq!(
        hits.at(right),
        Some(Hit::Decoration {
            node: custom,
            action: Action::Role {
                role: Role::Custom,
                node: custom,
            },
        }),
    );
    assert_eq!(hits.hovered_at(right), [FRAME, INNER, custom]);

    theme.root.children.last_mut().unwrap().role = Some(Role::Custom);
    let hits = Window::new(theme.clone(), 0, 100, 80).hits();
    assert_eq!(
        hits.at(left),
        Some(Hit::Decoration {
            node: INNER,
            action: Action::Role {
                role: Role::Custom,
                node: INNER,
            },
        }),
    );

    theme.root.children.last_mut().unwrap().role = None;
    theme.root.role = None;
    let hits = Window::new(theme, 0, 100, 80).hits();
    assert_eq!(
        hits.at(left),
        Some(Hit::Decoration {
            node: INNER,
            action: Action::None,
        }),
    );
}
