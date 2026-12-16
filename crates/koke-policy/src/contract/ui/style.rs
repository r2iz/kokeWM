// SPDX-License-Identifier: GPL-3.0-or-later
//! A node's style (m6-plan 3.28, 3.61, 3.62, 4.3a): every field is optional and `None` is
//! unspecified. The text fields are inherited from the parent's resolved style; the others
//! take their defaults. An override (hover, pressed, a case) sets only the fields it has.
//! Colors are `0xRRGGBBAA`, straight alpha, as untagged SDR.

/// A node's style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiStyle {
    /// How the children go; default row.
    pub direction: Option<UiDirection>,
    /// How the children line up across; default stretch.
    pub align_items: Option<UiAlign>,
    /// How the children spread along; default start.
    pub justify_content: Option<UiJustify>,
    /// Between the children, logical px (0 to 4096); default 0.
    pub gap: Option<f32>,
    /// Inside the box; default 0.
    pub padding: Option<UiEdges>,
    /// Outside it; default 0.
    pub margin: Option<UiEdges>,
    /// Default auto.
    pub width: Option<UiLength>,
    /// Default auto.
    pub height: Option<UiLength>,
    /// Default auto.
    pub min_width: Option<UiLength>,
    /// Default auto.
    pub min_height: Option<UiLength>,
    /// Default none.
    pub max_width: Option<UiLength>,
    /// Default none.
    pub max_height: Option<UiLength>,
    /// 0 to 64; default 0.
    pub grow: Option<f32>,
    /// 0 to 64; default 1.
    pub shrink: Option<f32>,
    /// 0 to 1024; default 0.
    pub border_width: Option<f32>,
    /// Default transparent.
    pub border_color: Option<u32>,
    /// 0 to 1024; default 0.
    pub corner_radius: Option<f32>,
    /// 0 to 1; default 1.
    pub opacity: Option<f32>,
    /// Inherited; the root's default sans-serif.
    pub font_family: Option<UiFontFamily>,
    /// Logical px, 4 to 256; inherited.
    pub font_size: Option<f32>,
    /// 100 to 900; inherited.
    pub font_weight: Option<u32>,
    /// Of text and icons; inherited.
    pub color: Option<u32>,
    /// Inherited.
    pub text_align: Option<UiTextAlign>,
    /// Inherited.
    pub overflow: Option<UiOverflow>,
    /// The text's shadows, back to front, at most 4; inherited; `Some` and empty: no text
    /// shadow. Version 5.
    pub text_shadows: Option<Vec<UiTextShadow>>,
    /// Draw-only, logical px (-256 to 256 each); default (0, 0).
    pub offset: Option<UiVec2>,
    /// Draw-only (0 to 4 each); default (1, 1).
    pub scale: Option<UiVec2>,
    /// Draw-only, degrees clockwise (-3600 to 3600); default 0.
    pub rotation: Option<f32>,
    /// The pivot of scale and rotation, tracks' too; default (0.5, 0.5).
    pub origin: Option<UiOrigin>,
    /// Default none (transparent).
    pub fill: Option<UiFill>,
    /// Default none.
    pub backdrop: Option<UiBackdrop>,
    /// Back to front, at most 4; `Some` and empty: no shadow; default none.
    pub shadows: Option<Vec<UiShadow>>,
    /// The node's own paint (not its children's); default normal.
    pub blend: Option<UiBlend>,
}

/// Four sides, logical px.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct UiEdges {
    /// The top.
    pub top: f32,
    /// The right.
    pub right: f32,
    /// The bottom.
    pub bottom: f32,
    /// The left.
    pub left: f32,
}

/// A length of a box.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum UiLength {
    /// What the layout gives it.
    Auto,
    /// Logical px (0 to 4096).
    Px(f32),
    /// Of the parent's box (0 to 1).
    Fraction(f32),
}

/// A font family.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiFontFamily {
    /// A generic family.
    Generic(UiGenericFamily),
    /// A family by its name, at most 64 bytes.
    Name(String),
}

/// How a box's children go.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiDirection {
    /// Left to right.
    Row,
    /// Top to bottom.
    Column,
}

/// How a box's children line up across.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiAlign {
    /// At the start.
    Start,
    /// In the middle.
    Center,
    /// At the end.
    End,
    /// Across the whole box.
    Stretch,
}

/// How a box's children spread along.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiJustify {
    /// At the start.
    Start,
    /// In the middle.
    Center,
    /// At the end.
    End,
    /// The space between them.
    SpaceBetween,
    /// The space around each.
    SpaceAround,
    /// The same space everywhere.
    SpaceEvenly,
}

/// A generic font family.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiGenericFamily {
    /// Sans-serif.
    SansSerif,
    /// Serif.
    Serif,
    /// Monospace.
    Monospace,
}

/// Where a text lines up.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiTextAlign {
    /// At the start.
    Start,
    /// In the middle.
    Center,
    /// At the end.
    End,
}

/// What a text too long for its box does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiOverflow {
    /// It is cut.
    Clip,
    /// It ends with an ellipsis.
    Ellipsis,
}

/// Two values.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiVec2 {
    /// Across.
    pub x: f32,
    /// Down.
    pub y: f32,
}

/// A point of a node's box, as fractions of it (0 to 1 each).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiOrigin {
    /// Across.
    pub x: f32,
    /// Down.
    pub y: f32,
}

/// How a node's box is filled.
#[derive(Clone, Debug, PartialEq)]
pub enum UiFill {
    /// One color.
    Solid(u32),
    /// A gradient.
    Gradient(UiGradient),
    /// An image.
    Image(UiImageFill),
    /// A shader of the policy's. Version 4.
    Shader(UiShaderFill),
}

/// A gradient.
#[derive(Clone, Debug, PartialEq)]
pub struct UiGradient {
    /// Its shape; `None`: linear at 180 degrees (to the bottom).
    pub shape: Option<UiGradientShape>,
    /// 2 to 8 stops, their offsets ascending.
    pub stops: Vec<UiStop>,
}

/// The shape of a gradient.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum UiGradientShape {
    /// Linear, at these degrees clockwise from the top.
    LinearDegrees(f32),
    /// Radial.
    Radial(UiRadial),
}

/// A radial gradient's circle.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiRadial {
    /// Its center; `None`: the middle of the box.
    pub center: Option<UiOrigin>,
    /// Its radius, of the box's longer side (0 to 4).
    pub radius: f32,
}

/// A gradient's stop.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiStop {
    /// Where, 0 to 1.
    pub offset: f32,
    /// Its color.
    pub color: u32,
}

/// An image that fills a node's box.
#[derive(Clone, Debug, PartialEq)]
pub struct UiImageFill {
    /// A [`DeclareImage`](crate::contract::DeclareImage)'s key.
    pub image_key: Vec<u8>,
    /// What it is fixed to; `None`: the node.
    pub anchor: Option<UiAnchor>,
    /// How it fits; `None`: stretched.
    pub fit: Option<UiFit>,
    /// 0 to 1; `None`: 1.
    pub opacity: Option<f32>,
}

/// A node's fill drawn by a shader of kind [`ShaderKind::UiFill`](crate::contract::ShaderKind)
/// (ADR-032 decision 9; m7-stage4-freeze 1.5). Version 4.
#[derive(Clone, Debug, PartialEq)]
pub struct UiShaderFill {
    /// A [`DeclareShader`](crate::contract::DeclareShader)'s key.
    pub key: Vec<u8>,
    /// The user values (the UI fill ABI's `p[4]`), at most 16.
    pub params: Vec<f32>,
    /// Drawn every frame while the node shows; `false`: cached while its inputs stay the same.
    pub animated: bool,
}

/// What an image fill is fixed to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiAnchor {
    /// The node's box.
    Node,
    /// The window's frame.
    Window,
    /// The output.
    Screen,
}

/// How an image fills its box.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiFit {
    /// Stretched to it.
    Stretch,
    /// Tiled.
    Tile,
    /// Scaled to cover it.
    Cover,
}

/// The blurred scene behind a node.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiBackdrop {
    /// Logical px, 0 to 64; 0: the tint alone.
    pub blur_radius: f32,
    /// 0 to 2; `None`: 1.
    pub saturation: Option<f32>,
    /// Over the blurred scene; alone when the budget drops the blur.
    pub tint: u32,
    /// Also under the window (the root's only); `None`: true.
    pub under_client: Option<bool>,
}

/// A shadow, or a glow.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiShadow {
    /// Its color.
    pub color: u32,
    /// Its blur, 0 to 256.
    pub radius: f32,
    /// Across, -256 to 256.
    pub offset_x: f32,
    /// Down, -256 to 256.
    pub offset_y: f32,
    /// How far it grows, 0 to 256.
    pub spread: f32,
    /// How it blends; `None`: normal.
    pub blend: Option<UiBlend>,
}

/// A shadow, a glow or an outline of a text's glyphs (version 5; m8-stage5-freeze 1.2): their
/// coverage grown by `spread`, then blurred, drawn under a text node's text (m8-plan 3.1).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiTextShadow {
    /// Its color (the text color's alpha is not applied to it).
    pub color: u32,
    /// Its blur, 0 to [`MAX_TEXT_SHADOW_RADIUS`](crate::ui::limits::MAX_TEXT_SHADOW_RADIUS).
    pub radius: f32,
    /// Across, -64 to 64.
    pub offset_x: f32,
    /// Down, -64 to 64.
    pub offset_y: f32,
    /// How far the glyphs' outline grows before the blur, 0 to 16.
    pub spread: f32,
    /// How it blends; `None`: normal.
    pub blend: Option<UiBlend>,
}

/// How a paint blends with what is under it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiBlend {
    /// Over it.
    Normal,
    /// Added to it.
    Add,
    /// Screened.
    Screen,
    /// Multiplied.
    Multiply,
}
