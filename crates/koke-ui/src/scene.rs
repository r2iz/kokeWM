// SPDX-License-Identifier: GPL-3.0-or-later
//! What to draw of a window's decoration (m6-plan 4.2, 4.3a; ADR-031 decisions 16, 34-36):
//! the present nodes' paints in logical px, in draw order, each with the transform, opacity
//! and tint its ancestors and its own [`Look`] compose.
//!
//! | Rule | |
//! |---|---|
//! | a node's order | shadows (back to front; the first [`MAX_SHADOWS`], also of an animator's look), the backdrop, the fill, the border, the text shadows (a text node's of a text that is not empty alone, back to front; the first [`MAX_TEXT_SHADOWS`]; m8-plan 3.1), the content (text, image, icon), then its children |
//! | the look | [`Look::of`] the resolved style and the laid-out box is the target; the app's [`Animator`] gives what to draw instead while a spring, a track, a binding or a FLIP box moves (its values, at the frame's target presentation time; [`crate::animate`]) |
//! | an animator's look | a gradient of more stops than [`STOPS`] is drawn with its first ones, one of fewer with the target's fill; the first [`MAX_SHADOWS`] shadows |
//! | a FLIP box (the look's box another than the laid-out one) | the shadows, the backdrop, the fill and the border fill it (the box between); an image or an icon keeps its laid-out size at its center; a text is placed in it by its alignment (its raster is never stretched) |
//! | composing | a node's transform is its parent's after its own: its offset, then its scale and rotation about its origin (of its drawn box); opacity and tint multiply down to the children; nothing is grouped into layers |
//! | a text shadow | its text's run and box (it is placed as its text is); its own color, the text's color's alpha not applied to it; the node's opacity and tint as the text's (J-8404); no layout room, hit or inset |
//! | not drawn | the client area (and its box takes no transform); a node with a scale of 0 on an axis, and its subtree; a paint of nothing (no fill, a border of no width or no alpha, an empty text and its text shadows, a shadow or a text shadow of no alpha) |
//! | the client area's corners | its own sampled radius and the inset rounding of its ancestors with axis-aligned circular corners, fitted together to the sampled client box |
//! | element ids | `(node, part)`, stable across revisions (m6-plan 4.12) |

use koke_geom::{Affine2, Point};

use crate::layout::{Layout, TextSize, UiPoint, UiRect, UiSpace, rect};
use crate::limits::{MAX_SHADOWS, MAX_TEXT_SHADOWS, STOPS};
use crate::node::{Content, Icon, NodeId};
use crate::resolve::Selection;
use crate::resolved::Resolved;
use crate::rounded::client_radii;
use crate::state::WindowFacts;
use crate::style::{
    Backdrop, Blend, Color, Fill, FontFamily, Overflow, Shadow, TextAlign, TextShadow, Vec2,
};
use crate::tree::Tree;

/// The values of a node that move (m6-plan 4.3a's animatable properties), as drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The box drawn (FLIP's; the laid-out box at rest).
    pub frame: UiRect,
    /// The fill.
    pub fill: Option<Fill>,
    /// The border's width.
    pub border_width: f32,
    /// The border's color.
    pub border_color: Color,
    /// The corner radius.
    pub corner_radius: f32,
    /// Of the node and its children.
    pub opacity: f32,
    /// The text's and the icons' color.
    pub color: Color,
    /// Back to front.
    pub shadows: Vec<Shadow>,
    /// The backdrop.
    pub backdrop: Option<Backdrop>,
    /// Logical px.
    pub offset: Vec2,
    /// About the origin.
    pub scale: Vec2,
    /// Degrees, clockwise, about the origin.
    pub rotation: f32,
    /// A track's tint of the node and its children (white: none).
    pub tint: Color,
    /// The text shadows, back to front.
    pub text_shadows: Vec<TextShadow>,
}

impl Look {
    /// The look at rest: `style`'s values in `frame`.
    pub fn of(style: &Resolved, frame: UiRect) -> Self {
        Self {
            frame,
            fill: style.fill.clone(),
            border_width: style.border_width,
            border_color: style.border_color,
            corner_radius: style.corner_radius,
            opacity: style.opacity,
            color: style.color,
            shadows: style.shadows.clone(),
            backdrop: style.backdrop,
            offset: style.offset,
            scale: style.scale,
            rotation: style.rotation,
            tint: Color::WHITE,
            text_shadows: style.text_shadows.clone(),
        }
    }
}

/// What the app's animations make of a node's look in this frame (m6-plan U5: springs,
/// tracks, bindings and FLIP boxes, evaluated at the frame's target presentation time).
pub trait Animator {
    /// Whether this animator may modify `node`'s look. Returning `false` skips constructing
    /// a temporary [`Look`] (and its clones) for `node`.
    fn affects(&self, _node: NodeId) -> bool {
        true
    }

    /// What to draw `node` with instead of `target`; `None`: `target`.
    fn look(&self, node: NodeId, target: &Look) -> Option<Look>;
}

/// Every node at rest: its target.
#[derive(Copy, Clone, Debug, Default)]
pub struct AtRest;

impl Animator for AtRest {
    fn affects(&self, _: NodeId) -> bool {
        false
    }

    fn look(&self, _: NodeId, _: &Look) -> Option<Look> {
        None
    }
}

/// Which paint of a node an item is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// Its shadow of this index.
    Shadow(u8),
    /// Its backdrop.
    Backdrop,
    /// Its fill.
    Fill,
    /// Its border.
    Border,
    /// Its text shadow of this index.
    TextShadow(u8),
    /// Its text, image or icon.
    Content,
}

/// A text to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPaint {
    /// The text (a title cut to [`crate::limits::TITLE_BYTES`]).
    pub text: String,
    /// Its family.
    pub family: FontFamily,
    /// Its size, logical px.
    pub size: f32,
    /// Its weight.
    pub weight: u32,
    /// Its color.
    pub color: Color,
    /// Where it sits in its box.
    pub align: TextAlign,
    /// What it does past its box.
    pub overflow: Overflow,
    /// Its measured size.
    pub measured: TextSize,
}

/// What an item paints.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    /// A shadow or a glow of the box.
    Shadow(Shadow),
    /// A blur of what is under the box, and its tint.
    Backdrop(Backdrop),
    /// The box's fill.
    Fill(Fill),
    /// The border, inside the box's edge.
    Border {
        /// Its width.
        width: f32,
        /// Its color.
        color: Color,
    },
    /// A text shadow of the box's text (drawn where the text is).
    TextShadow {
        /// The shadow.
        shadow: TextShadow,
        /// Its text.
        text: TextPaint,
    },
    /// A text in the box.
    Text(TextPaint),
    /// A declared image, by its key.
    Image(Vec<u8>),
    /// Draw the window's resolved app icon in this item.
    WindowAppIcon,
    /// A built-in glyph in the box.
    Icon {
        /// Which.
        icon: Icon,
        /// Its color.
        color: Color,
    },
}

/// One thing to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its node.
    pub node: NodeId,
    /// Which of the node's paints.
    pub part: Part,
    /// What it paints.
    pub paint: Paint,
    /// The box it paints in, before its transform.
    pub frame: UiRect,
    /// The box's corner radius.
    pub corner_radius: f32,
    /// The transform's rows `[[a, b, tx], [c, d, ty]]` ([`Item::transform`]).
    pub transform: [[f64; 3]; 2],
    /// Its opacity, its ancestors' included.
    pub opacity: f32,
    /// Its tint, its ancestors' included.
    pub tint: Color,
    /// How it mixes.
    pub blend: Blend,
}

impl Item {
    /// Its transform, of the decoration's logical px.
    pub fn transform(&self) -> Affine2<UiSpace> {
        Affine2::from_rows(self.transform)
    }

    /// Whether its transform is the identity.
    pub fn is_still(&self) -> bool {
        self.transform().is_identity()
    }
}

/// What to draw of a window's decoration, in draw order.
#[derive(Clone, Debug, PartialEq)]
pub struct UiScene {
    items: Vec<Item>,
    outer: UiRect,
    client: UiRect,
    client_clip: (UiRect, [f32; 4]),
}

impl UiScene {
    /// The scene of `tree` as `selection` and `layout` have it, for a window of `facts`,
    /// its looks from `animator` (the table of [`crate::scene`]).
    pub fn new(
        tree: &Tree,
        selection: &Selection,
        layout: &Layout,
        facts: &WindowFacts<'_>,
        animator: &dyn Animator,
    ) -> Self {
        #[derive(Copy, Clone)]
        struct Composed {
            transform: [[f64; 3]; 2],
            opacity: f32,
            tint: Color,
            rounding: Option<(UiRect, f64)>,
        }
        let mut items = Vec::new();
        let mut client_clip = (layout.client(), [0.0; 4]);
        let mut composed: Vec<Option<Composed>> = Vec::new();
        for visit in tree.walk() {
            let node = visit.node;
            composed.truncate(visit.depth - 1);
            let parent = composed.last().copied().flatten();
            let client_area = node.content == Content::ClientArea;
            if !client_area && visit.parent.is_some() && parent.is_none() {
                composed.push(None);
                continue;
            }
            let (Some(selected), Some(laid)) = (selection.at(visit.index), layout.get(node.id))
            else {
                composed.push(None);
                continue;
            };
            let style = &selected.style;
            let custom = if animator.affects(node.id) {
                let target = Look::of(style, laid.frame);
                animator
                    .look(node.id, &target)
                    .map(|look| bounded(look, &target))
            } else {
                None
            };
            let f = custom.as_ref().map_or(laid.frame, |look| look.frame);
            let corner_radius = custom
                .as_ref()
                .map_or(style.corner_radius, |look| look.corner_radius);
            if client_area {
                let radii = client_radii(
                    f,
                    f64::from(corner_radius),
                    composed.iter().flatten().filter_map(|a| a.rounding),
                );
                client_clip = (f, radii);
                composed.push(None);
                continue;
            }
            let scale = custom.as_ref().map_or(style.scale, |look| look.scale);
            if scale.x == 0.0 || scale.y == 0.0 {
                composed.push(None);
                continue;
            }
            let offset = custom.as_ref().map_or(style.offset, |look| look.offset);
            let rotation = custom.as_ref().map_or(style.rotation, |look| look.rotation);
            let opacity = custom.as_ref().map_or(style.opacity, |look| look.opacity);
            let tint = custom.as_ref().map_or(Color::WHITE, |look| look.tint);
            let border_width = custom
                .as_ref()
                .map_or(style.border_width, |look| look.border_width);
            let border_color = custom
                .as_ref()
                .map_or(style.border_color, |look| look.border_color);
            let color = custom.as_ref().map_or(style.color, |look| look.color);
            let backdrop = custom.as_ref().map_or(style.backdrop, |look| look.backdrop);
            let fill = custom
                .as_ref()
                .map_or(style.fill.as_ref(), |look| look.fill.as_ref());
            let shadows = custom
                .as_ref()
                .map_or(style.shadows.as_slice(), |look| look.shadows.as_slice());
            let text_shadows = custom
                .as_ref()
                .map_or(style.text_shadows.as_slice(), |look| {
                    look.text_shadows.as_slice()
                });
            let pivot: UiPoint = Point::new(
                f.left() + f.width() * f64::from(style.origin.x),
                f.top() + f.height() * f64::from(style.origin.y),
            );
            let own = Affine2::translation(f64::from(offset.x), f64::from(offset.y)).then(
                &Affine2::scaling(f64::from(scale.x), f64::from(scale.y))
                    .then(&Affine2::rotation(f64::from(rotation).to_radians()))
                    .about(pivot),
            );
            let transform = match parent {
                Some(p) => own.then(&Affine2::from_rows(p.transform)),
                None => own,
            }
            .rows();
            let here = Composed {
                transform,
                opacity: parent.map_or(1.0, |p| p.opacity) * opacity,
                tint: multiply(parent.map_or(Color::WHITE, |p| p.tint), tint),
                rounding: transformed_rounding(f, f64::from(corner_radius), transform),
            };
            let item = |part, paint, blend| Item {
                node: node.id,
                part,
                paint,
                frame: f,
                corner_radius,
                transform: here.transform,
                opacity: here.opacity,
                tint: here.tint,
                blend,
            };
            for (i, shadow) in shadows.iter().take(MAX_SHADOWS).enumerate() {
                if !shadow.color.is_transparent() {
                    let blend = shadow.blend.unwrap_or_default();
                    let part = Part::Shadow(u8::try_from(i).expect("at most MAX_SHADOWS"));
                    items.push(item(part, Paint::Shadow(*shadow), blend));
                }
            }
            if let Some(backdrop) = backdrop {
                items.push(item(
                    Part::Backdrop,
                    Paint::Backdrop(backdrop),
                    Blend::Normal,
                ));
            }
            if let Some(fill) = fill {
                items.push(item(Part::Fill, Paint::Fill(fill.clone()), style.blend));
            }
            if border_width > 0.0 && !border_color.is_transparent() {
                let border = Paint::Border {
                    width: border_width,
                    color: border_color,
                };
                items.push(item(Part::Border, border, style.blend));
            }
            let content = match &node.content {
                Content::Text(text) => {
                    let text = text.resolve(facts);
                    (!text.is_empty()).then(|| {
                        let text = TextPaint {
                            text: text.to_owned(),
                            family: style.font_family.clone(),
                            size: style.font_size,
                            weight: style.font_weight,
                            color,
                            align: style.text_align,
                            overflow: style.overflow,
                            measured: laid.text.unwrap_or_default(),
                        };
                        let shadows = text_shadows.iter().take(MAX_TEXT_SHADOWS);
                        for (i, shadow) in shadows.enumerate() {
                            if !shadow.color.is_transparent() {
                                let part = Part::TextShadow(
                                    u8::try_from(i).expect("at most MAX_TEXT_SHADOWS"),
                                );
                                let paint = Paint::TextShadow {
                                    shadow: *shadow,
                                    text: text.clone(),
                                };
                                items.push(item(part, paint, shadow.blend.unwrap_or_default()));
                            }
                        }
                        Paint::Text(text)
                    })
                }
                Content::Image(key) => Some(Paint::Image(key.clone())),
                Content::WindowAppIcon => Some(Paint::WindowAppIcon),
                Content::Icon(icon) => Some(Paint::Icon { icon: *icon, color }),
                Content::Box | Content::ClientArea => None,
            };
            if let Some(paint) = content {
                let mut content = item(Part::Content, paint, style.blend);
                if matches!(
                    node.content,
                    Content::Image(_) | Content::Icon(_) | Content::WindowAppIcon
                ) {
                    content.frame = centered(laid.frame, f);
                }
                items.push(content);
            }
            composed.push(Some(here));
        }
        Self {
            items,
            outer: layout.outer(),
            client: layout.client(),
            client_clip,
        }
    }

    /// The items, in draw order.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The decorated box.
    pub fn outer(&self) -> UiRect {
        self.outer
    }

    /// The window's laid-out box.
    pub fn client(&self) -> UiRect {
        self.client
    }

    /// The sampled client box's fitted radii in logical px, clockwise from the top-left corner.
    pub fn client_radii(&self) -> [f32; 4] {
        self.client_clip.1
    }

    /// The sampled client box together with its [`Self::client_radii`].
    pub fn client_clip(&self) -> (UiRect, [f32; 4]) {
        self.client_clip
    }
}

/// Maps a frame's circular corners into the untransformed client area's coordinate space.
fn transformed_rounding(
    frame: UiRect,
    radius: f64,
    [[sx, shear_x, tx], [shear_y, sy, ty]]: [[f64; 3]; 2],
) -> Option<(UiRect, f64)> {
    if !radius.is_finite()
        || radius <= 0.0
        || sx != sy
        || sx <= 0.0
        || shear_x != 0.0
        || shear_y != 0.0
    {
        return None;
    }
    let frame = UiRect::from_edges(
        frame.left() * sx + tx,
        frame.top() * sy + ty,
        frame.right() * sx + tx,
        frame.bottom() * sy + ty,
    )
    .ok()?;
    Some((frame, radius * sx))
}

/// An animator's look as the scene draws it (J-3792): a gradient of more stops than
/// [`STOPS`] keeps its first ones, one of fewer draws the target's fill.
fn bounded(mut look: Look, target: &Look) -> Look {
    if let Some(Fill::Gradient(gradient)) = &mut look.fill {
        if gradient.stops.len() < *STOPS.start() {
            look.fill = target.fill.clone();
        } else {
            gradient.stops.truncate(*STOPS.end());
        }
    }
    look
}

/// A box of `laid`'s size at the center of `drawn` (a FLIP box's image or icon).
fn centered(laid: UiRect, drawn: UiRect) -> UiRect {
    let (w, h) = (laid.width(), laid.height());
    rect(
        drawn.left() + (drawn.width() - w) / 2.0,
        drawn.top() + (drawn.height() - h) / 2.0,
        w,
        h,
    )
}

/// Two premultiplied-in-use tints multiplied, channel by channel.
pub(crate) fn multiply(a: Color, b: Color) -> Color {
    let (a, b) = (a.rgba(), b.rgba());
    let channel = |i: usize| ((u16::from(a[i]) * u16::from(b[i]) + 127) / 255) as u8;
    Color(u32::from_be_bytes([
        channel(0),
        channel(1),
        channel(2),
        channel(3),
    ]))
}
