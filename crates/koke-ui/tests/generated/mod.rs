// SPDX-License-Identifier: GPL-3.0-or-later
//! Pseudo-random trees for the equality tests: boxes, texts (literal, the title, the app
//! id), icons, images and the client area; `present` masks, cases, hover and pressed layers,
//! roles, and the paints and transforms the scene composes (shadows, a scale of 0, offsets,
//! rotations, opacities), in a space of two atoms (four combinations).
#![allow(dead_code)]

use koke_ui::{
    Atom, Case, Color, Combination, Content, Decoration, Direction, Fill, Icon, Length, Mask, Node,
    NodeId, PointerState, Role, Shadow, Sides, StateAtom, StateSpace, Style, Text, Tree, Vec2,
};

/// A xorshift generator: the same seed, the same trees.
pub struct Rand(u64);

impl Rand {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    /// A number below `n` (0 for `n` of 0).
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        if n == 0 { 0 } else { self.0 % n }
    }

    /// True one time in `n`.
    pub fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

/// The combinations of the generated trees' space.
pub const COMBINATIONS: u8 = 4;

/// The deepest a generated tree goes (its leaves one deeper).
const DEEPEST: usize = 14;

/// A tree of about `nodes` nodes (at least the root and the client area).
pub fn tree(rand: &mut Rand, nodes: usize) -> Tree {
    let mut made = 2;
    let mut next = 3u32;
    let mut children = Vec::new();
    while made < nodes {
        children.extend(grow(rand, 2, &mut made, nodes, &mut next));
    }
    let at = rand.below(children.len() as u64 + 1) as usize;
    children.insert(at, Node::new(2, Content::ClientArea));
    let mut root = Node::boxed(1, children).with_role(Role::ResizeEdge);
    root.style = style(rand);
    root.cases = cases(rand);
    Tree::new(Decoration {
        root,
        space: StateSpace {
            atoms: vec![
                Atom::State(StateAtom::Focused),
                Atom::State(StateAtom::Maximized),
            ],
        },
        ..Decoration::default()
    })
    .expect("a generated tree is valid")
}

/// A pointer on a few of `tree`'s nodes (ids 1 to `next`), pressed on fewer.
pub fn pointer(rand: &mut Rand, nodes: usize) -> PointerState {
    let any = |rand: &mut Rand| NodeId(1 + rand.below(nodes as u64 + 1) as u32);
    let hovered = (0..rand.below(4)).map(|_| any(rand)).collect();
    let pressed = (0..rand.below(2)).map(|_| any(rand)).collect();
    PointerState { hovered, pressed }
}

/// A combination of the generated trees' space.
pub fn combination(rand: &mut Rand) -> Combination {
    Combination(rand.below(u64::from(COMBINATIONS)) as u8)
}

fn grow(
    rand: &mut Rand,
    depth: usize,
    made: &mut usize,
    target: usize,
    next: &mut u32,
) -> Vec<Node> {
    let mut out = Vec::new();
    for _ in 0..1 + rand.below(6) {
        if *made >= target {
            break;
        }
        *made += 1;
        let id = *next;
        *next += 1;
        let mut node = match rand.below(8) {
            _ if depth < DEEPEST && rand.one_in(3) => {
                let kids = grow(rand, depth + 1, made, target, next);
                Node::boxed(id, kids)
            }
            0 | 1 => Node::new(id, Content::Text(Text::Literal(format!("t{id}")))),
            2 => Node::new(id, Content::Text(Text::WindowTitle)),
            3 => Node::new(id, Content::Text(Text::WindowAppId)),
            4 => Node::new(
                id,
                Content::Icon([Icon::Close, Icon::Maximize, Icon::Minimize][id as usize % 3]),
            ),
            5 => Node::new(id, Content::Image(vec![id as u8, 7])),
            _ => Node::boxed(id, vec![]),
        };
        node.style = style(rand);
        if rand.one_in(3) {
            node.cases = cases(rand);
        }
        if rand.one_in(4) {
            node.hover = Style {
                fill: Some(Fill::Solid(Color(0x10_20_30_FF))),
                padding: Some(Sides::all(2.0)),
                ..Style::default()
            };
        }
        if rand.one_in(6) {
            node.pressed = Style {
                opacity: Some(0.5),
                width: Some(Length::Px(30.0)),
                ..Style::default()
            };
        }
        if rand.one_in(3) {
            node.present = Some(mask(rand));
        }
        if rand.one_in(5) {
            let roles = [Role::Close, Role::Maximize, Role::Move, Role::Title];
            node.role = Some(roles[rand.below(4) as usize]);
        }
        out.push(node);
    }
    out
}

fn mask(rand: &mut Rand) -> Mask {
    Mask::of((0..COMBINATIONS).filter(|_| rand.one_in(2)))
}

fn cases(rand: &mut Rand) -> Vec<Case> {
    (0..1 + rand.below(3))
        .map(|_| Case {
            when: mask(rand),
            style: style(rand),
        })
        .collect()
}

/// A style setting a few fields, each at random.
fn style(rand: &mut Rand) -> Style {
    let mut s = Style::default();
    if rand.one_in(3) {
        s.direction = Some(if rand.one_in(2) {
            Direction::Row
        } else {
            Direction::Column
        });
    }
    if rand.one_in(3) {
        s.padding = Some(Sides::all(rand.below(5) as f32));
    }
    if rand.one_in(4) {
        s.gap = Some(rand.below(4) as f32);
    }
    if rand.one_in(4) {
        s.grow = Some(rand.below(3) as f32);
    }
    if rand.one_in(5) {
        s.height = Some(Length::Px(10.0 + rand.below(20) as f32));
    }
    if rand.one_in(3) {
        s.fill = Some(Fill::Solid(Color(
            rand.below(u64::from(u32::MAX)) as u32 | 0xFF,
        )));
    }
    if rand.one_in(4) {
        s.border_width = Some(1.0 + rand.below(2) as f32);
        s.border_color = Some(Color(0x80_80_80_FF));
    }
    if rand.one_in(5) {
        s.corner_radius = Some(rand.below(8) as f32);
    }
    if rand.one_in(5) {
        s.opacity = Some(0.25 * (1 + rand.below(4)) as f32);
    }
    if rand.one_in(6) {
        s.shadows = Some(
            (0..rand.below(5))
                .map(|i| Shadow {
                    color: Color(0x00_00_00_80 | i as u32),
                    radius: 4.0,
                    offset_x: 1.0,
                    offset_y: 2.0,
                    spread: 0.0,
                    blend: None,
                })
                .collect(),
        );
    }
    if rand.one_in(8) {
        s.scale = Some(Vec2 {
            x: [0.0, 0.5, 1.5][rand.below(3) as usize],
            y: 1.0,
        });
    }
    if rand.one_in(8) {
        s.offset = Some(Vec2 { x: 3.0, y: -2.0 });
    }
    if rand.one_in(10) {
        s.rotation = Some(15.0);
    }
    if rand.one_in(5) {
        s.font_size = Some(10.0 + rand.below(10) as f32);
    }
    s
}
