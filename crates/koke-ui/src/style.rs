// SPDX-License-Identifier: GPL-3.0-or-later
//! A node's style as declared (m6-plan 3.28, 3.61, 3.62, 4.3a): every field is optional and
//! `None` is unspecified. An override (a case, hover, pressed) sets only the fields it has
//! ([`Style::overlaid`]); [`crate::Resolved`] turns the layers into concrete values.
//!
//! Colors are [`Color`]s, `0xRRGGBBAA` with straight alpha, as untagged SDR (m6-plan 3.35).

/// A color, `0xRRGGBBAA`, straight alpha, as untagged SDR (m6-plan 3.35).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

impl Color {
    /// Fully transparent.
    pub const TRANSPARENT: Self = Self(0);
    /// Opaque white.
    pub const WHITE: Self = Self(0xFFFF_FFFF);

    /// Its red, green, blue and alpha bytes.
    pub fn rgba(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }

    /// Whether its alpha is 0.
    pub fn is_transparent(self) -> bool {
        self.0 & 0xFF == 0
    }
}

/// The main axis of a box's children.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Left to right (the default).
    #[default]
    Row,
    /// Top to bottom.
    Column,
}

/// Where a box puts its children across the main axis.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    /// At the start.
    Start,
    /// In the middle.
    Center,
    /// At the end.
    End,
    /// Across the whole box (the default).
    #[default]
    Stretch,
}

/// Where a box puts its children along the main axis.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Justify {
    /// At the start (the default).
    #[default]
    Start,
    /// In the middle.
    Center,
    /// At the end.
    End,
    /// The room between the children, none at the ends.
    SpaceBetween,
    /// The room around each child.
    SpaceAround,
    /// The same room between the children and at the ends.
    SpaceEvenly,
}

/// The four sides of a box, in logical px.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Sides {
    /// The top.
    pub top: f32,
    /// The right.
    pub right: f32,
    /// The bottom.
    pub bottom: f32,
    /// The left.
    pub left: f32,
}

impl Sides {
    /// The same on every side.
    pub fn all(v: f32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }
}

/// A length of a box.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum Length {
    /// From the content and the flex rules (the default; for a maximum: no limit).
    #[default]
    Auto,
    /// Logical px.
    Px(f32),
    /// Of the parent's box, `0..=1`.
    Fraction(f32),
}

/// A font family.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// A generic family, which kokeWM's configuration names.
    Generic(GenericFamily),
    /// A family's name, at most 64 bytes.
    Name(String),
}

impl Default for FontFamily {
    fn default() -> Self {
        Self::Generic(GenericFamily::SansSerif)
    }
}

/// The generic font families.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum GenericFamily {
    /// Sans-serif.
    SansSerif,
    /// Serif.
    Serif,
    /// Monospace.
    Monospace,
}

/// Where a text sits in its box.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// At the start (the default).
    #[default]
    Start,
    /// In the middle.
    Center,
    /// At the end.
    End,
}

/// What a text longer than its box does.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Overflow {
    /// It is cut at the box.
    Clip,
    /// It ends in `…` (the default).
    #[default]
    Ellipsis,
}

/// Two numbers: an offset in logical px, or a scale.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Vec2 {
    /// Across.
    pub x: f32,
    /// Down.
    pub y: f32,
}

/// A point of a node's box as fractions of it, `0..=1` each.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Origin {
    /// Across.
    pub x: f32,
    /// Down.
    pub y: f32,
}

impl Default for Origin {
    fn default() -> Self {
        Self { x: 0.5, y: 0.5 }
    }
}

/// How a node's box is filled (m6-plan 3.62).
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    /// One color.
    Solid(Color),
    /// A gradient.
    Gradient(Gradient),
    /// A declared image.
    Image(ImageFill),
    /// Drawn by a declared shader (version 4's `UiShaderFill`; m7-plan 4.7, G6): kokeWM
    /// draws it into a cache of the node's physical size and composites that as an image of
    /// the node's box.
    Shader(ShaderFill),
}

/// A fill drawn by a declared shader of the UI fill kind ([`Fill::Shader`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderFill {
    /// The shader's key (a `DeclareShader`'s).
    pub key: Vec<u8>,
    /// Its user values (`p[4]`), at most 16; the others are 0.
    pub params: Vec<f32>,
    /// Drawn every frame while the node shows (its time moves); else only when what it
    /// reads changes.
    pub animated: bool,
}

/// A gradient of 2 to 8 stops ([`crate::limits::STOPS`]; other counts are refused).
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    /// Its shape; `None`: linear, 180 degrees (to the bottom).
    pub shape: Option<GradientShape>,
    /// The stops, their offsets ascending (equal ones too) after their clamp to `0..=1`;
    /// others are refused.
    pub stops: Vec<Stop>,
}

/// A gradient's shape.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GradientShape {
    /// Linear, degrees clockwise from the top.
    Linear(f32),
    /// Radial.
    Radial(Radial),
}

/// A radial gradient's circle.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Radial {
    /// Its center; `None`: the box's.
    pub center: Option<Origin>,
    /// Its radius, a fraction of the box's longer side (`0..=4`).
    pub radius: f32,
}

/// A gradient's stop.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Stop {
    /// Where, `0..=1`.
    pub offset: f32,
    /// Its color.
    pub color: Color,
}

/// A fill of a declared image.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageFill {
    /// The image's key (a `DeclareImage`'s).
    pub image_key: Vec<u8>,
    /// What it is fixed to; `None`: the node.
    pub anchor: Option<Anchor>,
    /// How it fills the box; `None`: stretched.
    pub fit: Option<Fit>,
    /// Its opacity, `0..=1`; `None`: 1.
    pub opacity: Option<f32>,
}

/// What an image fill is fixed to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Anchor {
    /// The node's box.
    Node,
    /// The window.
    Window,
    /// The output.
    Screen,
}

/// How an image fills a box.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Stretched over it.
    Stretch,
    /// Repeated at its own size.
    Tile,
    /// Scaled to cover it, cut.
    Cover,
}

/// A blur of what is under a node, and a tint over it (m6-plan 3.62).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Backdrop {
    /// Logical px, `0..=64`; 0: the tint alone.
    pub blur_radius: f32,
    /// `0..=2`; `None`: 1.
    pub saturation: Option<f32>,
    /// Over the blurred scene; alone when the budget drops the blur.
    pub tint: Color,
    /// The root's only: whether it goes under the client too; `None`: it does.
    pub under_client: Option<bool>,
}

/// A shadow or a glow.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Shadow {
    /// Its color.
    pub color: Color,
    /// Its blur radius, `0..=256`.
    pub radius: f32,
    /// Across, `-256..=256`.
    pub offset_x: f32,
    /// Down, `-256..=256`.
    pub offset_y: f32,
    /// How far it grows past the box, `0..=256`.
    pub spread: f32,
    /// How it mixes; `None`: normal.
    pub blend: Option<Blend>,
}

/// A text shadow, a glow or an outline of a text's glyphs (m8-plan 3.1): their coverage grown
/// by `spread`, then blurred by `radius` (a Gaussian of a third of it, as a [`Shadow`]'s
/// radius; 0: a hard edge), drawn under the text in `color` (the text's own color's alpha is
/// not applied to it; the node's opacity and tint are).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextShadow {
    /// Its color.
    pub color: Color,
    /// Its blur radius, `0..=`[`MAX_TEXT_SHADOW_RADIUS`](crate::limits::MAX_TEXT_SHADOW_RADIUS).
    pub radius: f32,
    /// Across, `±`[`MAX_TEXT_SHADOW_OFFSET`](crate::limits::MAX_TEXT_SHADOW_OFFSET).
    pub offset_x: f32,
    /// Down, `±`[`MAX_TEXT_SHADOW_OFFSET`](crate::limits::MAX_TEXT_SHADOW_OFFSET).
    pub offset_y: f32,
    /// How far the glyphs' outline grows before the blur,
    /// `0..=`[`MAX_TEXT_SHADOW_SPREAD`](crate::limits::MAX_TEXT_SHADOW_SPREAD) (with radius 0:
    /// an outline of this width).
    pub spread: f32,
    /// How it mixes; `None`: normal.
    pub blend: Option<Blend>,
}

/// How a paint mixes with what is under it (m6-plan 4.3a).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Over (the default).
    #[default]
    Normal,
    /// Added.
    Add,
    /// Screened.
    Screen,
    /// Multiplied.
    Multiply,
}

/// A node's style, or an override of it: every field is optional.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    /// Layout: the main axis.
    pub direction: Option<Direction>,
    /// Layout: across the main axis.
    pub align_items: Option<Align>,
    /// Layout: along the main axis.
    pub justify_content: Option<Justify>,
    /// Layout: between the children, logical px.
    pub gap: Option<f32>,
    /// Layout: inside the box.
    pub padding: Option<Sides>,
    /// Layout: outside the box.
    pub margin: Option<Sides>,
    /// Layout.
    pub width: Option<Length>,
    /// Layout.
    pub height: Option<Length>,
    /// Layout.
    pub min_width: Option<Length>,
    /// Layout.
    pub min_height: Option<Length>,
    /// Layout.
    pub max_width: Option<Length>,
    /// Layout.
    pub max_height: Option<Length>,
    /// Layout: how much of the room left it takes.
    pub grow: Option<f32>,
    /// Layout: how much it gives when there is too little room.
    pub shrink: Option<f32>,
    /// Look: drawn inside the box's edge; it takes no layout room.
    pub border_width: Option<f32>,
    /// Look.
    pub border_color: Option<Color>,
    /// Look.
    pub corner_radius: Option<f32>,
    /// Look: of the node and its children.
    pub opacity: Option<f32>,
    /// Text: inherited.
    pub font_family: Option<FontFamily>,
    /// Text: inherited, logical px.
    pub font_size: Option<f32>,
    /// Text: inherited, `100..=900`.
    pub font_weight: Option<u32>,
    /// Text and icons: inherited.
    pub color: Option<Color>,
    /// Text: inherited.
    pub text_align: Option<TextAlign>,
    /// Text: inherited.
    pub overflow: Option<Overflow>,
    /// Draw-only: logical px.
    pub offset: Option<Vec2>,
    /// Draw-only.
    pub scale: Option<Vec2>,
    /// Draw-only: degrees, clockwise.
    pub rotation: Option<f32>,
    /// Draw-only: the pivot of scale and rotation.
    pub origin: Option<Origin>,
    /// Aero paint.
    pub fill: Option<Fill>,
    /// Aero paint; at most [`crate::limits::MAX_BACKDROP_NODES`] nodes of a tree have one
    /// in any of their styles.
    pub backdrop: Option<Backdrop>,
    /// Aero paint, at most [`crate::limits::MAX_SHADOWS`]: `Some` of none is no shadow, over
    /// a layer below's.
    pub shadows: Option<Vec<Shadow>>,
    /// Aero paint: the node's own paint (its children do not inherit it).
    pub blend: Option<Blend>,
    /// Text: inherited, drawn under a text node's text, back to front, at most
    /// [`crate::limits::MAX_TEXT_SHADOWS`]: `Some` of none is no text shadow, over the
    /// parent's (m8-plan 3.1).
    pub text_shadows: Option<Vec<TextShadow>>,
}

macro_rules! overlay_fields {
    ($into:ident, $over:ident: $($field:ident),* $(,)?) => {
        $(if $over.$field.is_some() {
            $into.$field = $over.$field.clone();
        })*
    };
}

impl Style {
    /// `self` with the fields `over` has taken from it.
    pub fn overlaid(&self, over: &Style) -> Style {
        let mut style = self.clone();
        overlay_fields!(style, over:
            direction, align_items, justify_content, gap, padding, margin, width, height,
            min_width, min_height, max_width, max_height, grow, shrink, border_width,
            border_color, corner_radius, opacity, font_family, font_size, font_weight, color,
            text_align, overflow, offset, scale, rotation, origin, fill, backdrop, shadows,
            blend, text_shadows,
        );
        style
    }

    /// Whether it sets no field (a layer of no effect).
    pub(crate) fn sets_nothing(&self) -> bool {
        let Style {
            direction,
            align_items,
            justify_content,
            gap,
            padding,
            margin,
            width,
            height,
            min_width,
            min_height,
            max_width,
            max_height,
            grow,
            shrink,
            border_width,
            border_color,
            corner_radius,
            opacity,
            font_family,
            font_size,
            font_weight,
            color,
            text_align,
            overflow,
            offset,
            scale,
            rotation,
            origin,
            fill,
            backdrop,
            shadows,
            blend,
            text_shadows,
        } = self;
        direction.is_none()
            && align_items.is_none()
            && justify_content.is_none()
            && gap.is_none()
            && padding.is_none()
            && margin.is_none()
            && width.is_none()
            && height.is_none()
            && min_width.is_none()
            && min_height.is_none()
            && max_width.is_none()
            && max_height.is_none()
            && grow.is_none()
            && shrink.is_none()
            && border_width.is_none()
            && border_color.is_none()
            && corner_radius.is_none()
            && opacity.is_none()
            && font_family.is_none()
            && font_size.is_none()
            && font_weight.is_none()
            && color.is_none()
            && text_align.is_none()
            && overflow.is_none()
            && offset.is_none()
            && scale.is_none()
            && rotation.is_none()
            && origin.is_none()
            && fill.is_none()
            && backdrop.is_none()
            && shadows.is_none()
            && blend.is_none()
            && text_shadows.is_none()
    }

    /// The name of its first number that is NaN or infinite (m6-plan 4.3: refused, not
    /// clamped).
    pub fn first_not_finite(&self) -> Option<&'static str> {
        let finite = |v: f32| v.is_finite();
        let sides = |s: &Sides| [s.top, s.right, s.bottom, s.left].into_iter().all(finite);
        let length = |l: &Length| match l {
            Length::Auto => true,
            Length::Px(v) | Length::Fraction(v) => v.is_finite(),
        };
        let pair = |a: f32, b: f32| a.is_finite() && b.is_finite();
        let checks: [(&'static str, bool); 23] = [
            ("gap", self.gap.is_none_or(finite)),
            ("padding", self.padding.as_ref().is_none_or(sides)),
            ("margin", self.margin.as_ref().is_none_or(sides)),
            ("width", self.width.as_ref().is_none_or(length)),
            ("height", self.height.as_ref().is_none_or(length)),
            ("min_width", self.min_width.as_ref().is_none_or(length)),
            ("min_height", self.min_height.as_ref().is_none_or(length)),
            ("max_width", self.max_width.as_ref().is_none_or(length)),
            ("max_height", self.max_height.as_ref().is_none_or(length)),
            ("grow", self.grow.is_none_or(finite)),
            ("shrink", self.shrink.is_none_or(finite)),
            ("border_width", self.border_width.is_none_or(finite)),
            ("corner_radius", self.corner_radius.is_none_or(finite)),
            ("opacity", self.opacity.is_none_or(finite)),
            ("font_size", self.font_size.is_none_or(finite)),
            ("offset", self.offset.is_none_or(|v| pair(v.x, v.y))),
            ("scale", self.scale.is_none_or(|v| pair(v.x, v.y))),
            ("rotation", self.rotation.is_none_or(finite)),
            ("origin", self.origin.is_none_or(|o| pair(o.x, o.y))),
            ("fill", self.fill.as_ref().is_none_or(fill_is_finite)),
            (
                "backdrop",
                self.backdrop
                    .is_none_or(|b| b.blur_radius.is_finite() && b.saturation.is_none_or(finite)),
            ),
            (
                "shadows",
                self.shadows.as_ref().is_none_or(|all| {
                    all.iter().all(|s| {
                        [s.radius, s.offset_x, s.offset_y, s.spread]
                            .into_iter()
                            .all(finite)
                    })
                }),
            ),
            (
                "text_shadows",
                self.text_shadows.as_ref().is_none_or(|all| {
                    all.iter().all(|s| {
                        [s.radius, s.offset_x, s.offset_y, s.spread]
                            .into_iter()
                            .all(finite)
                    })
                }),
            ),
        ];
        checks.into_iter().find(|(_, ok)| !ok).map(|(name, _)| name)
    }
}

fn fill_is_finite(fill: &Fill) -> bool {
    match fill {
        Fill::Solid(_) => true,
        Fill::Gradient(g) => {
            let shape = match g.shape {
                None => true,
                Some(GradientShape::Linear(degrees)) => degrees.is_finite(),
                Some(GradientShape::Radial(r)) => {
                    r.radius.is_finite()
                        && r.center.is_none_or(|c| c.x.is_finite() && c.y.is_finite())
                }
            };
            shape && g.stops.iter().all(|s| s.offset.is_finite())
        }
        Fill::Image(image) => image.opacity.is_none_or(f32::is_finite),
        Fill::Shader(shader) => shader.params.iter().all(|p| p.is_finite()),
    }
}
