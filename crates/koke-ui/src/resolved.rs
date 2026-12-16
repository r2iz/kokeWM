// SPDX-License-Identifier: GPL-3.0-or-later
//! A node's style with every field (m6-plan 4.3a), and how a node's layers resolve to it:
//! the first table of [`crate::resolve`] but presence.
//!
//! A [`Layer`] is a style packed to the fields it sets, so that resolving reads those fields
//! alone and a tree's layers lie close (C-16, J-5007: a tree whose every node sets its own
//! style and has cases).

use crate::limits::{MAX_TEXT_SHADOW_OFFSET, MAX_TEXT_SHADOW_RADIUS, MAX_TEXT_SHADOW_SPREAD};
use crate::style::{
    Align, Backdrop, Blend, Color, Direction, Fill, FontFamily, GradientShape, Justify, Length,
    Origin, Overflow, Radial, Shadow, Sides, Stop, Style, TextAlign, TextShadow, Vec2,
};

/// A style with every field: the layers of a node in a combination, its parent's text
/// fields, the defaults, clamped.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// Layout.
    pub direction: Direction,
    /// Layout.
    pub align_items: Align,
    /// Layout.
    pub justify_content: Justify,
    /// Layout, logical px.
    pub gap: f32,
    /// Layout.
    pub padding: Sides,
    /// Layout.
    pub margin: Sides,
    /// Layout.
    pub width: Length,
    /// Layout.
    pub height: Length,
    /// Layout.
    pub min_width: Length,
    /// Layout.
    pub min_height: Length,
    /// Layout; [`Length::Auto`]: no limit.
    pub max_width: Length,
    /// Layout; [`Length::Auto`]: no limit.
    pub max_height: Length,
    /// Layout.
    pub grow: f32,
    /// Layout.
    pub shrink: f32,
    /// Look.
    pub border_width: f32,
    /// Look.
    pub border_color: Color,
    /// Look.
    pub corner_radius: f32,
    /// Look.
    pub opacity: f32,
    /// Text.
    pub font_family: FontFamily,
    /// Text, logical px.
    pub font_size: f32,
    /// Text.
    pub font_weight: u32,
    /// Text and icons.
    pub color: Color,
    /// Text.
    pub text_align: TextAlign,
    /// Text.
    pub overflow: Overflow,
    /// Draw-only.
    pub offset: Vec2,
    /// Draw-only.
    pub scale: Vec2,
    /// Draw-only, degrees.
    pub rotation: f32,
    /// Draw-only.
    pub origin: Origin,
    /// Aero paint.
    pub fill: Option<Fill>,
    /// Aero paint.
    pub backdrop: Option<Backdrop>,
    /// Aero paint, back to front.
    pub shadows: Vec<Shadow>,
    /// Aero paint.
    pub blend: Blend,
    /// Text, back to front.
    pub text_shadows: Vec<TextShadow>,
}

/// The defaults of m6-plan 4.3a (the root's parent's text fields included: sans-serif,
/// 13 logical px, 400, white, start, ellipsis, no text shadow).
impl Default for Resolved {
    fn default() -> Self {
        Self {
            direction: Direction::Row,
            align_items: Align::Stretch,
            justify_content: Justify::Start,
            gap: 0.0,
            padding: Sides::default(),
            margin: Sides::default(),
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            grow: 0.0,
            shrink: 1.0,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
            corner_radius: 0.0,
            opacity: 1.0,
            font_family: FontFamily::default(),
            font_size: 13.0,
            font_weight: 400,
            color: Color::WHITE,
            text_align: TextAlign::Start,
            overflow: Overflow::Ellipsis,
            offset: Vec2::default(),
            scale: Vec2 { x: 1.0, y: 1.0 },
            rotation: 0.0,
            origin: Origin::default(),
            fill: None,
            backdrop: None,
            shadows: Vec::new(),
            blend: Blend::Normal,
            text_shadows: Vec::new(),
        }
    }
}

impl Resolved {
    /// `style` (the layers already overlaid) over the defaults, its text fields inherited
    /// from `parent`, clamped.
    pub fn of(style: &Style, parent: &Resolved) -> Self {
        Self::over(Layer::of(style).iter(), parent)
    }

    /// `layers` overlaid, the lowest first (each field from the last that sets it), as
    /// [`Self::of`] the style they make: without making it.
    pub(crate) fn over<'a>(layers: impl Iterator<Item = &'a Layer>, parent: &Resolved) -> Self {
        let mut resolved = Self::under(parent);
        for layer in layers {
            for value in &layer.values {
                resolved.take(value);
            }
        }
        resolved
    }

    /// The defaults, the text fields `parent`'s.
    fn under(parent: &Resolved) -> Self {
        Self {
            font_family: parent.font_family.clone(),
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            color: parent.color,
            text_align: parent.text_align,
            overflow: parent.overflow,
            text_shadows: parent.text_shadows.clone(),
            ..Self::default()
        }
    }
}

/// What a layout reads of a resolved style, kept beside it (C-16: the layout reads these
/// compact rows, and a snapshot of the selection copies none).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayoutStyle {
    pub(crate) direction: Direction,
    pub(crate) align_items: Align,
    pub(crate) justify_content: Justify,
    pub(crate) gap: f32,
    pub(crate) padding: Sides,
    pub(crate) margin: Sides,
    pub(crate) width: Length,
    pub(crate) height: Length,
    pub(crate) min_width: Length,
    pub(crate) min_height: Length,
    pub(crate) max_width: Length,
    pub(crate) max_height: Length,
    pub(crate) grow: f32,
    pub(crate) shrink: f32,
}

impl LayoutStyle {
    /// The layout fields of `r`.
    pub(crate) fn of(r: &Resolved) -> Self {
        Self {
            direction: r.direction,
            align_items: r.align_items,
            justify_content: r.justify_content,
            gap: r.gap,
            padding: r.padding,
            margin: r.margin,
            width: r.width,
            height: r.height,
            min_width: r.min_width,
            min_height: r.min_height,
            max_width: r.max_width,
            max_height: r.max_height,
            grow: r.grow,
            shrink: r.shrink,
        }
    }
}

/// A style that sets something, packed to what it sets, as a layer of a node (its base
/// style, a case's, hover's or pressed's) is kept to be resolved.
#[derive(Clone, Debug)]
pub(crate) struct Layer {
    values: Box<[Value]>,
    sets_text: bool,
}

impl Layer {
    /// `style` as a layer; `None` when it sets nothing.
    pub(crate) fn of(style: &Style) -> Option<Self> {
        let values = Value::all(style);
        (!values.is_empty()).then(|| Self {
            sets_text: values.iter().any(Value::is_text),
            values: values.into_boxed_slice(),
        })
    }

    /// Whether it sets one of the inherited text fields.
    pub(crate) fn sets_text(&self) -> bool {
        self.sets_text
    }
}

/// Every field of [`Style`] (the pattern is exhaustive) with the type a [`Layer`] keeps it as
/// and how [`Resolved`] takes it, clamped to m6-plan 4.3's ranges: [`Value`] is a field set,
/// one variant a field.
macro_rules! resolved_fields {
    ($($field:ident: $kept:ty => $take:expr),* $(,)?) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Debug)]
        enum Value {
            $($field($kept)),*
        }

        impl Value {
            fn is_text(&self) -> bool {
                matches!(
                    self,
                    Self::font_family(_)
                        | Self::font_size(_)
                        | Self::font_weight(_)
                        | Self::color(_)
                        | Self::text_align(_)
                        | Self::overflow(_)
                        | Self::text_shadows(_)
                )
            }

            /// The fields `style` sets, in [`Style`]'s order.
            fn all(style: &Style) -> Vec<Self> {
                let Style { $($field),* } = style;
                let mut values = Vec::new();
                $(
                    if let Some(value) = $field {
                        values.push(Self::$field(value.clone().into()));
                    }
                )*
                values
            }
        }

        impl Resolved {
            /// `value`, over its field.
            fn take(&mut self, value: &Value) {
                match value {
                    $(Value::$field(value) => self.$field = $take(value)),*
                }
            }
        }
    };
}

fn px(v: f32) -> f32 {
    v.clamp(0.0, 4096.0)
}

fn sides(s: &Sides) -> Sides {
    Sides {
        top: px(s.top),
        right: px(s.right),
        bottom: px(s.bottom),
        left: px(s.left),
    }
}

fn length(l: &Length) -> Length {
    match *l {
        Length::Auto => Length::Auto,
        Length::Px(v) => Length::Px(px(v)),
        Length::Fraction(v) => Length::Fraction(v.clamp(0.0, 1.0)),
    }
}

fn vec2(v: &Vec2, lo: f32, hi: f32) -> Vec2 {
    Vec2 {
        x: v.x.clamp(lo, hi),
        y: v.y.clamp(lo, hi),
    }
}

resolved_fields! {
    direction: Direction => |v: &Direction| *v,
    align_items: Align => |v: &Align| *v,
    justify_content: Justify => |v: &Justify| *v,
    gap: f32 => |v: &f32| px(*v),
    padding: Sides => sides,
    margin: Sides => sides,
    width: Length => length,
    height: Length => length,
    min_width: Length => length,
    min_height: Length => length,
    max_width: Length => length,
    max_height: Length => length,
    grow: f32 => |v: &f32| v.clamp(0.0, 64.0),
    shrink: f32 => |v: &f32| v.clamp(0.0, 64.0),
    border_width: f32 => |v: &f32| v.clamp(0.0, 1024.0),
    border_color: Color => |v: &Color| *v,
    corner_radius: f32 => |v: &f32| v.clamp(0.0, 1024.0),
    opacity: f32 => |v: &f32| v.clamp(0.0, 1.0),
    font_family: FontFamily => |v: &FontFamily| v.clone(),
    font_size: f32 => |v: &f32| v.clamp(4.0, 256.0),
    font_weight: u32 => |v: &u32| (*v).clamp(100, 900),
    color: Color => |v: &Color| *v,
    text_align: TextAlign => |v: &TextAlign| *v,
    overflow: Overflow => |v: &Overflow| *v,
    offset: Vec2 => |v: &Vec2| vec2(v, -256.0, 256.0),
    scale: Vec2 => |v: &Vec2| vec2(v, 0.0, 4.0),
    rotation: f32 => |v: &f32| v.clamp(-3600.0, 3600.0),
    origin: Origin => |o: &Origin| Origin {
        x: o.x.clamp(0.0, 1.0),
        y: o.y.clamp(0.0, 1.0),
    },
    fill: Box<Fill> => clamped_fill,
    backdrop: Backdrop => |b: &Backdrop| Some(Backdrop {
        blur_radius: b.blur_radius.clamp(0.0, 64.0),
        saturation: Some(b.saturation.unwrap_or(1.0).clamp(0.0, 2.0)),
        tint: b.tint,
        under_client: Some(b.under_client.unwrap_or(true)),
    }),
    shadows: Vec<Shadow> => |v: &Vec<Shadow>| v
        .iter()
        .map(|s| Shadow {
            color: s.color,
            radius: s.radius.clamp(0.0, 256.0),
            offset_x: s.offset_x.clamp(-256.0, 256.0),
            offset_y: s.offset_y.clamp(-256.0, 256.0),
            spread: s.spread.clamp(0.0, 256.0),
            blend: Some(s.blend.unwrap_or_default()),
        })
        .collect(),
    blend: Blend => |v: &Blend| *v,
    text_shadows: Vec<TextShadow> => |v: &Vec<TextShadow>| v
        .iter()
        .map(|s| TextShadow {
            color: s.color,
            radius: s.radius.clamp(0.0, MAX_TEXT_SHADOW_RADIUS),
            offset_x: s.offset_x.clamp(-MAX_TEXT_SHADOW_OFFSET, MAX_TEXT_SHADOW_OFFSET),
            offset_y: s.offset_y.clamp(-MAX_TEXT_SHADOW_OFFSET, MAX_TEXT_SHADOW_OFFSET),
            spread: s.spread.clamp(0.0, MAX_TEXT_SHADOW_SPREAD),
            blend: Some(s.blend.unwrap_or_default()),
        })
        .collect(),
}

fn clamped_fill(fill: &Fill) -> Option<Fill> {
    Some(clamp_fill(fill.clone()))
}

fn clamp_fill(fill: Fill) -> Fill {
    match fill {
        Fill::Solid(c) => Fill::Solid(c),
        Fill::Gradient(mut g) => {
            g.shape = Some(match g.shape {
                None => GradientShape::Linear(180.0),
                Some(GradientShape::Linear(degrees)) => GradientShape::Linear(degrees),
                Some(GradientShape::Radial(r)) => GradientShape::Radial(Radial {
                    center: Some(r.center.map_or(Origin::default(), |c| Origin {
                        x: c.x.clamp(0.0, 1.0),
                        y: c.y.clamp(0.0, 1.0),
                    })),
                    radius: r.radius.clamp(0.0, 4.0),
                }),
            });
            g.stops = g
                .stops
                .into_iter()
                .map(|s| Stop {
                    offset: s.offset.clamp(0.0, 1.0),
                    color: s.color,
                })
                .collect();
            Fill::Gradient(g)
        }
        Fill::Image(mut image) => {
            image.opacity = Some(image.opacity.unwrap_or(1.0).clamp(0.0, 1.0));
            Fill::Image(image)
        }
        Fill::Shader(shader) => Fill::Shader(shader),
    }
}
