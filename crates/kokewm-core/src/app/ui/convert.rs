// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's UI declarations as `koke-ui`'s types (m6-plan 3.27; ADR-031 decision 4): the
//! one place the contract's DTOs become trees kokeWM lays out, as `app::policy::bridge` is
//! for the policy's commands.
//!
//! | Contract | koke-ui |
//! |---|---|
//! | `UiDecoration` (insets `None`: 0) | [`Decoration`]; its `match`, `default_package` and `rebuild_on` are the slot's ([`crate::app::ui::places`]) |
//! | `UiNode`, `UiStyle`, `UiCase`, `UiMask` and the rest | the same fields, one for one (a mask of fewer than 32 bytes: the missing bytes hold nothing); a backdrop's `under_client` on a node other than the root is dropped (the root's alone; [`under_client_off_root`] for the warning where a tree is made) |
//! | a curve (segments, timed animations) | `koke_anim`'s: Bézier and LUT as they are; a spring, which a timed curve of koke-ui cannot follow, linear (J-4098) |
//! | version 5's text shadows (`UiTextShadow`), their animation (`TEXT_SHADOWS`) and mix (`TEXT_SHADOW_MIX`) | [`TextShadow`], [`Property::TextShadows`], [`BindTarget::TextShadowMix`] (m8-plan 3.1) |
//! | version 5's angle (a live cursor's tree's alone) | [`InputComponent::Angle`] (m8-plan 3.2) |
//!
//! The declarations come checked (`koke_policy::ui::check`): nothing here refuses. A tree
//! [`Tree::new`] still refuses is told by [`tree`].

use koke_policy::contract::Curve as ContractCurve;
use koke_policy::contract::ui::{
    UiAlign, UiAnchor, UiAnimation, UiAtom, UiBackdrop, UiBindTarget, UiBinding, UiBlend, UiCase,
    UiContent, UiDecoration, UiDirection, UiEdges, UiFill, UiFit, UiFontFamily, UiGenericFamily,
    UiGradientShape, UiIcon, UiInputComponent, UiInsets, UiInsetsCase, UiInteraction, UiJustify,
    UiLength, UiMask, UiMatchField, UiMatchKind, UiMotion, UiMotionValue, UiNode, UiNodeId,
    UiOrigin, UiOverflow, UiProperty, UiPropertyAnimation, UiRole, UiShadow, UiStage, UiStateAtom,
    UiStyle, UiText, UiTextAlign, UiTextShadow, UiTrigger, UiVec2,
};
use koke_ui::{
    Align, Anchor, Animation, Atom, Backdrop, BindTarget, Binding, BindingSource, Blend, Case,
    Color, Content, Decoration, Direction, Edges, Fill, Fit, FontFamily, GenericFamily, Gradient,
    GradientShape, Icon, ImageFill, InputComponent, Insets, InsetsCase, Justify, Length, Mask,
    MatchField, MatchKind, Matcher, Motion, MotionValue, Node, NodeId, Origin, Overflow, Property,
    PropertyAnimation, Radial, Role, Segment, ShaderFill, Shadow, Sides, SpinBack, SpringSpec,
    Stage, StateAtom, StateSpace, Stop, Style, Text, TextAlign, TextShadow, Track, Tree, TreeError,
    Trigger, Vec2,
};

/// The tree of a slot's (or a window's) declared decoration, checked by `koke-ui`.
pub(crate) fn tree(decoration: &UiDecoration) -> Result<Tree, TreeError> {
    Tree::new(self::decoration(decoration))
}

/// A declared decoration as `koke-ui`'s.
pub(crate) fn decoration(d: &UiDecoration) -> Decoration {
    Decoration {
        insets: d.insets.map_or_else(Insets::default, insets),
        insets_cases: d.insets_cases.iter().map(insets_case).collect(),
        space: StateSpace {
            atoms: d
                .space
                .as_ref()
                .map(|s| s.atoms.iter().map(atom).collect())
                .unwrap_or_default(),
        },
        root: root(&d.root),
    }
}

/// The root node: `under_client` is its alone (m6-plan 3.62, the contract's `UiBackdrop`):
/// on any other node it is dropped (J-4480), so that node's backdrop goes under the client
/// as one that says nothing. Where a tree is made, [`under_client_off_root`] tells whether
/// to warn.
fn root(n: &UiNode) -> Node {
    let mut root = node(n);
    for child in &mut root.children {
        drop_under_client(child);
    }
    root
}

/// Drops `under_client` from every style of `node` and its subtree.
fn drop_under_client(node: &mut Node) {
    let styles = [&mut node.style, &mut node.hover, &mut node.pressed]
        .into_iter()
        .chain(node.cases.iter_mut().map(|c| &mut c.style));
    for style in styles {
        if let Some(b) = &mut style.backdrop {
            b.under_client = None;
        }
    }
    for child in &mut node.children {
        drop_under_client(child);
    }
}

/// Whether `d`'s backdrop says `under_client` on a node other than its root (what
/// [`decoration`] drops).
pub(crate) fn under_client_off_root(d: &UiDecoration) -> bool {
    fn says(node: &UiNode) -> bool {
        let styles = [&node.style, &node.hover, &node.pressed]
            .into_iter()
            .flatten()
            .chain(node.cases.iter().map(|c| &c.style));
        styles
            .filter_map(|s| s.backdrop.as_ref())
            .any(|b| b.under_client.is_some())
            || node.children.iter().any(says)
    }
    d.root.children.iter().any(says)
}

/// A node id as `koke-ui`'s.
pub(crate) fn node_id(id: UiNodeId) -> NodeId {
    NodeId(id.0)
}

/// A `koke-ui` node id as the contract's.
pub(crate) fn ui_node_id(id: NodeId) -> UiNodeId {
    UiNodeId(id.0)
}

/// An atom of a state space or of a slot's rebuild inputs.
pub(crate) fn atom(a: &UiAtom) -> Atom {
    match a {
        UiAtom::State(s) => Atom::State(state_atom(*s)),
        UiAtom::Matcher(m) => Atom::Matcher(Matcher {
            field: match m.field {
                UiMatchField::Title => MatchField::Title,
                UiMatchField::AppId => MatchField::AppId,
            },
            kind: match m.kind {
                UiMatchKind::Exact => MatchKind::Exact,
                UiMatchKind::Prefix => MatchKind::Prefix,
                UiMatchKind::Glob => MatchKind::Glob,
            },
            pattern: m.pattern.clone(),
        }),
    }
}

fn state_atom(a: UiStateAtom) -> StateAtom {
    match a {
        UiStateAtom::Hovered => StateAtom::Hovered,
        UiStateAtom::Pressed => StateAtom::Pressed,
        UiStateAtom::Focused => StateAtom::Focused,
        UiStateAtom::Maximized => StateAtom::Maximized,
        UiStateAtom::Fullscreen => StateAtom::Fullscreen,
        UiStateAtom::SnappedLeft => StateAtom::SnappedLeft,
        UiStateAtom::SnappedRight => StateAtom::SnappedRight,
        UiStateAtom::SnappedTop => StateAtom::SnappedTop,
        UiStateAtom::SnappedBottom => StateAtom::SnappedBottom,
        UiStateAtom::Moving => StateAtom::Moving,
        UiStateAtom::Resizing => StateAtom::Resizing,
        UiStateAtom::Urgent => StateAtom::Urgent,
        UiStateAtom::Xwayland => StateAtom::Xwayland,
        UiStateAtom::Captured => StateAtom::Captured,
        UiStateAtom::HasIcon => StateAtom::HasIcon,
    }
}

fn insets(i: UiInsets) -> Insets {
    Insets {
        top: i.top,
        right: i.right,
        bottom: i.bottom,
        left: i.left,
    }
}

fn insets_case(c: &UiInsetsCase) -> InsetsCase {
    InsetsCase {
        when: mask(&c.when),
        insets: insets(c.insets),
    }
}

fn mask(m: &UiMask) -> Mask {
    let mut bits = [0u8; 32];
    for (to, from) in bits.iter_mut().zip(&m.bits) {
        *to = *from;
    }
    Mask(bits)
}

fn node(n: &UiNode) -> Node {
    Node {
        id: node_id(n.id),
        role: n.role.map(role),
        edges: n.edges.map(|e| Edges {
            top: e.top,
            bottom: e.bottom,
            left: e.left,
            right: e.right,
        }),
        children: n.children.iter().map(node).collect(),
        content: content(&n.content),
        style: n.style.as_ref().map_or_else(Style::default, style),
        hover: n.hover.as_ref().map_or_else(Style::default, style),
        pressed: n.pressed.as_ref().map_or_else(Style::default, style),
        edge_band: n.edge_band,
        motion: n.motion.as_ref().map(motion),
        cases: n.cases.iter().map(case).collect(),
        present: n.present.as_ref().map(mask),
        animation: n.animation.as_ref().map(animation),
        animations: n.animations.iter().map(property_animation).collect(),
        bindings: n.bindings.iter().map(binding).collect(),
    }
}

fn role(r: UiRole) -> Role {
    match r {
        UiRole::Close => Role::Close,
        UiRole::Maximize => Role::Maximize,
        UiRole::Minimize => Role::Minimize,
        UiRole::Move => Role::Move,
        UiRole::ResizeEdge => Role::ResizeEdge,
        UiRole::Title => Role::Title,
        UiRole::Custom => Role::Custom,
    }
}

fn content(c: &UiContent) -> Content {
    match c {
        UiContent::Box => Content::Box,
        UiContent::Text(t) => Content::Text(match t {
            UiText::Literal(s) => Text::Literal(s.clone()),
            UiText::WindowTitle => Text::WindowTitle,
            UiText::WindowAppId => Text::WindowAppId,
        }),
        UiContent::ImageKey(key) => Content::Image(key.clone()),
        UiContent::WindowAppIcon => Content::WindowAppIcon,
        UiContent::ClientArea => Content::ClientArea,
        UiContent::Icon(i) => Content::Icon(match i {
            UiIcon::Close => Icon::Close,
            UiIcon::Maximize => Icon::Maximize,
            UiIcon::Restore => Icon::Restore,
            UiIcon::Minimize => Icon::Minimize,
        }),
    }
}

fn case(c: &UiCase) -> Case {
    Case {
        when: mask(&c.when),
        style: style(&c.style),
    }
}

fn color(c: u32) -> Color {
    Color(c)
}

fn sides(e: UiEdges) -> Sides {
    Sides {
        top: e.top,
        right: e.right,
        bottom: e.bottom,
        left: e.left,
    }
}

fn length(l: UiLength) -> Length {
    match l {
        UiLength::Auto => Length::Auto,
        UiLength::Px(v) => Length::Px(v),
        UiLength::Fraction(v) => Length::Fraction(v),
    }
}

fn vec2(v: UiVec2) -> Vec2 {
    Vec2 { x: v.x, y: v.y }
}

fn origin(o: UiOrigin) -> Origin {
    Origin { x: o.x, y: o.y }
}

fn blend(b: UiBlend) -> Blend {
    match b {
        UiBlend::Normal => Blend::Normal,
        UiBlend::Add => Blend::Add,
        UiBlend::Screen => Blend::Screen,
        UiBlend::Multiply => Blend::Multiply,
    }
}

fn style(s: &UiStyle) -> Style {
    Style {
        direction: s.direction.map(|d| match d {
            UiDirection::Row => Direction::Row,
            UiDirection::Column => Direction::Column,
        }),
        align_items: s.align_items.map(|a| match a {
            UiAlign::Start => Align::Start,
            UiAlign::Center => Align::Center,
            UiAlign::End => Align::End,
            UiAlign::Stretch => Align::Stretch,
        }),
        justify_content: s.justify_content.map(|j| match j {
            UiJustify::Start => Justify::Start,
            UiJustify::Center => Justify::Center,
            UiJustify::End => Justify::End,
            UiJustify::SpaceBetween => Justify::SpaceBetween,
            UiJustify::SpaceAround => Justify::SpaceAround,
            UiJustify::SpaceEvenly => Justify::SpaceEvenly,
        }),
        gap: s.gap,
        padding: s.padding.map(sides),
        margin: s.margin.map(sides),
        width: s.width.map(length),
        height: s.height.map(length),
        min_width: s.min_width.map(length),
        min_height: s.min_height.map(length),
        max_width: s.max_width.map(length),
        max_height: s.max_height.map(length),
        grow: s.grow,
        shrink: s.shrink,
        border_width: s.border_width,
        border_color: s.border_color.map(color),
        corner_radius: s.corner_radius,
        opacity: s.opacity,
        font_family: s.font_family.as_ref().map(|f| match f {
            UiFontFamily::Generic(g) => FontFamily::Generic(match g {
                UiGenericFamily::SansSerif => GenericFamily::SansSerif,
                UiGenericFamily::Serif => GenericFamily::Serif,
                UiGenericFamily::Monospace => GenericFamily::Monospace,
            }),
            UiFontFamily::Name(name) => FontFamily::Name(name.clone()),
        }),
        font_size: s.font_size,
        font_weight: s.font_weight,
        color: s.color.map(color),
        text_align: s.text_align.map(|a| match a {
            UiTextAlign::Start => TextAlign::Start,
            UiTextAlign::Center => TextAlign::Center,
            UiTextAlign::End => TextAlign::End,
        }),
        overflow: s.overflow.map(|o| match o {
            UiOverflow::Clip => Overflow::Clip,
            UiOverflow::Ellipsis => Overflow::Ellipsis,
        }),
        offset: s.offset.map(vec2),
        scale: s.scale.map(vec2),
        rotation: s.rotation,
        origin: s.origin.map(origin),
        fill: s.fill.as_ref().map(fill),
        backdrop: s.backdrop.map(backdrop),
        shadows: s
            .shadows
            .as_ref()
            .map(|shadows| shadows.iter().map(shadow).collect()),
        blend: s.blend.map(blend),
        text_shadows: s
            .text_shadows
            .as_ref()
            .map(|shadows| shadows.iter().map(text_shadow).collect()),
    }
}

fn fill(f: &UiFill) -> Fill {
    match f {
        UiFill::Solid(c) => Fill::Solid(color(*c)),
        UiFill::Gradient(g) => Fill::Gradient(Gradient {
            shape: g.shape.map(|shape| match shape {
                UiGradientShape::LinearDegrees(deg) => GradientShape::Linear(deg),
                UiGradientShape::Radial(r) => GradientShape::Radial(Radial {
                    center: r.center.map(origin),
                    radius: r.radius,
                }),
            }),
            stops: g
                .stops
                .iter()
                .map(|s| Stop {
                    offset: s.offset,
                    color: color(s.color),
                })
                .collect(),
        }),
        UiFill::Image(i) => Fill::Image(ImageFill {
            image_key: i.image_key.clone(),
            anchor: i.anchor.map(|a| match a {
                UiAnchor::Node => Anchor::Node,
                UiAnchor::Window => Anchor::Window,
                UiAnchor::Screen => Anchor::Screen,
            }),
            fit: i.fit.map(|f| match f {
                UiFit::Stretch => Fit::Stretch,
                UiFit::Tile => Fit::Tile,
                UiFit::Cover => Fit::Cover,
            }),
            opacity: i.opacity,
        }),
        UiFill::Shader(shader) => Fill::Shader(ShaderFill {
            key: shader.key.clone(),
            params: shader.params.clone(),
            animated: shader.animated,
        }),
    }
}

fn backdrop(b: UiBackdrop) -> Backdrop {
    Backdrop {
        blur_radius: b.blur_radius,
        saturation: b.saturation,
        tint: color(b.tint),
        under_client: b.under_client,
    }
}

fn shadow(s: &UiShadow) -> Shadow {
    Shadow {
        color: color(s.color),
        radius: s.radius,
        offset_x: s.offset_x,
        offset_y: s.offset_y,
        spread: s.spread,
        blend: s.blend.map(blend),
    }
}

fn text_shadow(s: &UiTextShadow) -> TextShadow {
    TextShadow {
        color: color(s.color),
        radius: s.radius,
        offset_x: s.offset_x,
        offset_y: s.offset_y,
        spread: s.spread,
        blend: s.blend.map(blend),
    }
}

fn motion(m: &UiMotion) -> Motion {
    Motion {
        tracks: m
            .tracks
            .iter()
            .map(|t| Track {
                trigger: trigger(t.trigger),
                segments: t
                    .segments
                    .iter()
                    .map(|s| Segment {
                        delay_ms: s.delay_ms,
                        duration_ms: s.duration_ms,
                        value: match s.value {
                            UiMotionValue::Offset(v) => MotionValue::Offset(vec2(v)),
                            UiMotionValue::Scale(v) => MotionValue::Scale(vec2(v)),
                            UiMotionValue::Rotation(r) => MotionValue::Rotation(r),
                            UiMotionValue::Opacity(o) => MotionValue::Opacity(o),
                            UiMotionValue::Tint(c) => MotionValue::Tint(color(c)),
                        },
                        curve: s.curve.as_ref().map(curve),
                    })
                    .collect(),
                repeat: t.repeat,
            })
            .collect(),
    }
}

fn trigger(t: UiTrigger) -> Trigger {
    match t {
        UiTrigger::Appear => Trigger::Appear,
        UiTrigger::HoverEnter => Trigger::HoverEnter,
        UiTrigger::HoverLeave => Trigger::HoverLeave,
        UiTrigger::Press => Trigger::Press,
        UiTrigger::Release => Trigger::Release,
        UiTrigger::FocusGain => Trigger::FocusGain,
        UiTrigger::FocusLoss => Trigger::FocusLoss,
        UiTrigger::Click => Trigger::Click,
    }
}

/// A checked contract curve as koke-anim's; a spring (which a timed track or animation of
/// koke-ui has no way to follow) and anything koke-anim still refuses: linear.
pub(crate) fn curve(c: &ContractCurve) -> koke_anim::Curve {
    let made = match c {
        ContractCurve::Bezier(b) => koke_anim::CubicBezier::new(b.x1, b.y1, b.x2, b.y2)
            .ok()
            .map(koke_anim::Curve::CubicBezier),
        ContractCurve::Lut(values) => {
            let values: Vec<f64> = values.iter().map(|v| f64::from(*v)).collect();
            koke_anim::Lut::new(&values).ok().map(koke_anim::Curve::Lut)
        }
        ContractCurve::Spring(_) => None,
    };
    made.unwrap_or(koke_anim::Curve::Linear)
}

pub(crate) fn animation(a: &UiAnimation) -> Animation {
    match a {
        UiAnimation::None => Animation::None,
        UiAnimation::Spring(s) => Animation::Spring(SpringSpec {
            response: s.response,
            damping_fraction: s.damping_fraction,
        }),
        UiAnimation::Timed(spec) => Animation::Timed {
            duration_ms: spec.duration_ms,
            curve: spec.curve.as_ref().map(curve),
        },
    }
}

fn property_animation(p: &UiPropertyAnimation) -> PropertyAnimation {
    PropertyAnimation {
        property: match p.property {
            UiProperty::Fill => Property::Fill,
            UiProperty::Border => Property::Border,
            UiProperty::Color => Property::Color,
            UiProperty::Opacity => Property::Opacity,
            UiProperty::CornerRadius => Property::CornerRadius,
            UiProperty::Shadows => Property::Shadows,
            UiProperty::Transform => Property::Transform,
            UiProperty::Backdrop => Property::Backdrop,
            UiProperty::Layout => Property::Layout,
            UiProperty::TextShadows => Property::TextShadows,
        },
        animation: animation(&p.animation),
    }
}

fn binding(b: &UiBinding) -> Binding {
    Binding {
        target: match b.target {
            UiBindTarget::OffsetX => BindTarget::OffsetX,
            UiBindTarget::OffsetY => BindTarget::OffsetY,
            UiBindTarget::Scale => BindTarget::Scale,
            UiBindTarget::ScaleX => BindTarget::ScaleX,
            UiBindTarget::ScaleY => BindTarget::ScaleY,
            UiBindTarget::Rotation => BindTarget::Rotation,
            UiBindTarget::Opacity => BindTarget::Opacity,
            UiBindTarget::FillMix => BindTarget::FillMix,
            UiBindTarget::ColorMix => BindTarget::ColorMix,
            UiBindTarget::ShadowMix => BindTarget::ShadowMix,
            UiBindTarget::TextShadowMix => BindTarget::TextShadowMix,
        },
        source: source(b.source),
        component: component(b.component),
        stages: b.stages.iter().map(stage).collect(),
        mix_to: color(b.mix_to),
        chase: b.chase.as_ref().map_or(Animation::None, animation),
        spin_back: b.spin_back.as_ref().map(|spec| SpinBack {
            duration_ms: spec.duration_ms,
            curve: spec.curve.as_ref().map(curve),
            ms_per_degree: b.spin_back_ms_per_degree,
        }),
    }
}

/// A checked contract interaction as koke-ui's binding source (a declared effect's binding
/// takes it too: `app::effects::declared`).
pub(crate) fn source(i: UiInteraction) -> BindingSource {
    match i {
        UiInteraction::Pointer => BindingSource::Pointer,
        UiInteraction::Press => BindingSource::Press,
        UiInteraction::WindowDrag => BindingSource::WindowDrag,
        UiInteraction::WindowResize => BindingSource::WindowResize,
    }
}

/// A contract input component as koke-ui's (the angle is a live cursor's tree's alone:
/// koke-policy refuses it elsewhere).
pub(crate) fn component(c: UiInputComponent) -> InputComponent {
    match c {
        UiInputComponent::X => InputComponent::X,
        UiInputComponent::Y => InputComponent::Y,
        UiInputComponent::Length => InputComponent::Length,
        UiInputComponent::VelocityX => InputComponent::VelocityX,
        UiInputComponent::VelocityY => InputComponent::VelocityY,
        UiInputComponent::Speed => InputComponent::Speed,
        UiInputComponent::Angle => InputComponent::Angle,
    }
}

/// A checked contract stage as koke-ui's.
pub(crate) fn stage(s: &UiStage) -> Stage {
    match *s {
        UiStage::Map(m) => Stage::Map {
            in0: m.in0,
            in1: m.in1,
            out0: m.out0,
            out1: m.out1,
        },
        UiStage::Clamp(c) => Stage::Clamp {
            min: c.min,
            max: c.max,
        },
        UiStage::Rubber(r) => Stage::Rubber {
            min: r.min,
            max: r.max,
            range: r.range,
        },
    }
}

#[cfg(test)]
mod tests;
