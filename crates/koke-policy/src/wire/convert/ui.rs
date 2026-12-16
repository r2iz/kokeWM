// SPDX-License-Identifier: GPL-3.0-or-later
//! The UI tree, the images and the taskbar's requests (version 3). An enum field the wire
//! may leave out is an `Option`; one it holds must be a value of its enum.

use super::super::WireError;
use super::super::pb;
use super::super::pb::{
    toplevel_action, ui_animation, ui_atom, ui_content, ui_declare, ui_fill, ui_font_family,
    ui_gradient, ui_length, ui_motion_value, ui_op, ui_stage, ui_text,
};
use super::{each, required};
use crate::contract::ui::{
    UiAlign, UiAnchor, UiAnimation, UiAtom, UiBackdrop, UiBindTarget, UiBinding, UiBlend, UiCase,
    UiClamp, UiContent, UiDecoration, UiDirection, UiEdges, UiEventKind, UiFill, UiFit,
    UiFontFamily, UiGenericFamily, UiGradient, UiGradientShape, UiIcon, UiImageFill,
    UiInputComponent, UiInsert, UiInsets, UiInsetsCase, UiInteraction, UiJustify, UiLength, UiMap,
    UiMask, UiMatchField, UiMatchKind, UiMatcher, UiMotion, UiMotionValue, UiNode, UiNodeId, UiOp,
    UiOrigin, UiOverflow, UiProperty, UiPropertyAnimation, UiRadial, UiRebuildInputs, UiRole,
    UiRubber, UiSegment, UiSetInsets, UiSetMotion, UiSetStyle, UiSetText, UiShaderFill, UiShadow,
    UiSlotKind, UiSpring, UiStage, UiStateAtom, UiStateSpace, UiStop, UiStyle, UiStyleState,
    UiText, UiTextAlign, UiTextShadow, UiTrack, UiTrigger, UiVec2,
};
use crate::contract::{
    DeclareImage, FullscreenAction, ToplevelAction, ToplevelRequest, UiDeclare, UiEvent, UiPatch,
    UiSlotId, UiStateNotice,
};

wire_enum!(ui_role: UiRole <-> UiRole {
    Close, Maximize, Minimize, Move, ResizeEdge, Title, Custom
});
wire_enum!(ui_icon: UiIcon <-> UiIcon { Close, Maximize, Restore, Minimize });
wire_enum!(ui_direction: UiDirection <-> UiDirection { Row, Column });
wire_enum!(ui_align: UiAlign <-> UiAlign { Start, Center, End, Stretch });
wire_enum!(ui_justify: UiJustify <-> UiJustify {
    Start, Center, End, SpaceBetween, SpaceAround, SpaceEvenly
});
wire_enum!(ui_generic_family: UiGenericFamily <-> UiGenericFamily { SansSerif, Serif, Monospace });
wire_enum!(ui_text_align: UiTextAlign <-> UiTextAlign { Start, Center, End });
wire_enum!(ui_overflow: UiOverflow <-> UiOverflow { Clip, Ellipsis });
wire_enum!(ui_anchor: UiAnchor <-> UiAnchor { Node, Window, Screen });
wire_enum!(ui_fit: UiFit <-> UiFit { Stretch, Tile, Cover });
wire_enum!(ui_blend: UiBlend <-> UiBlend { Normal, Add, Screen, Multiply });
wire_enum!(ui_style_state: UiStyleState <-> UiStyleState { Base, Hover, Pressed });
wire_enum!(ui_event_kind: UiEventKind <-> UiEventKind { Click });
wire_enum!(ui_trigger: UiTrigger <-> UiTrigger {
    Appear, HoverEnter, HoverLeave, Press, Release, FocusGain, FocusLoss, Click
});
wire_enum!(ui_state_atom: UiStateAtom <-> UiStateAtom {
    Hovered, Pressed, Focused, Maximized, Fullscreen, SnappedLeft, SnappedRight, SnappedTop,
    SnappedBottom, Moving, Resizing, Urgent, Xwayland, Captured, HasIcon
});
wire_enum!(ui_match_field: UiMatchField <-> UiMatchField { Title, AppId });
wire_enum!(ui_match_kind: UiMatchKind <-> UiMatchKind { Exact, Prefix, Glob });
wire_enum!(ui_property: UiProperty <-> UiProperty {
    Fill, Border, Color, Opacity, CornerRadius, Shadows, Transform, Backdrop, Layout, TextShadows
});
wire_enum!(ui_bind_target: UiBindTarget <-> UiBindTarget {
    OffsetX, OffsetY, Scale, ScaleX, ScaleY, Rotation, Opacity, FillMix, ColorMix, ShadowMix,
    TextShadowMix
});
wire_enum!(pub(super) ui_interaction: UiInteraction <-> UiInteraction {
    Pointer, Press, WindowDrag, WindowResize
});
wire_enum!(pub(super) ui_input_component: UiInputComponent <-> UiInputComponent {
    X, Y, Length, VelocityX, VelocityY, Speed, Angle
});

/// An optional enum field: absent is `None`, present must be a value of its enum.
fn optional<T>(
    value: Option<i32>,
    read: fn(i32, &'static str) -> Result<T, WireError>,
    field: &'static str,
) -> Result<Option<T>, WireError> {
    value.map(|v| read(v, field)).transpose()
}

fn wire<P, C: Into<P>>(value: Option<C>) -> Option<P> {
    value.map(Into::into)
}

fn read<P, C: TryFrom<P, Error = WireError>>(value: Option<P>) -> Result<Option<C>, WireError> {
    value.map(C::try_from).transpose()
}

// --- Ids and plain values. ---

impl From<UiNodeId> for pb::UiNodeId {
    fn from(UiNodeId(value): UiNodeId) -> Self {
        Self { value }
    }
}

impl From<pb::UiNodeId> for UiNodeId {
    fn from(pb::UiNodeId { value }: pb::UiNodeId) -> Self {
        Self(value)
    }
}

impl From<UiSlotId> for pb::UiSlotId {
    fn from(UiSlotId(value): UiSlotId) -> Self {
        Self { value }
    }
}

impl From<pb::UiSlotId> for UiSlotId {
    fn from(pb::UiSlotId { value }: pb::UiSlotId) -> Self {
        Self(value)
    }
}

impl From<UiInsets> for pb::UiInsets {
    fn from(
        UiInsets {
            top,
            right,
            bottom,
            left,
        }: UiInsets,
    ) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

impl From<pb::UiInsets> for UiInsets {
    fn from(
        pb::UiInsets {
            top,
            right,
            bottom,
            left,
        }: pb::UiInsets,
    ) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

impl From<UiEdges> for pb::UiEdges {
    fn from(
        UiEdges {
            top,
            right,
            bottom,
            left,
        }: UiEdges,
    ) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

impl From<pb::UiEdges> for UiEdges {
    fn from(
        pb::UiEdges {
            top,
            right,
            bottom,
            left,
        }: pb::UiEdges,
    ) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

impl From<UiVec2> for pb::UiVec2 {
    fn from(UiVec2 { x, y }: UiVec2) -> Self {
        Self { x, y }
    }
}

impl From<pb::UiVec2> for UiVec2 {
    fn from(pb::UiVec2 { x, y }: pb::UiVec2) -> Self {
        Self { x, y }
    }
}

impl From<UiOrigin> for pb::UiOrigin {
    fn from(UiOrigin { x, y }: UiOrigin) -> Self {
        Self { x, y }
    }
}

impl From<pb::UiOrigin> for UiOrigin {
    fn from(pb::UiOrigin { x, y }: pb::UiOrigin) -> Self {
        Self { x, y }
    }
}

impl From<UiMask> for pb::UiMask {
    fn from(UiMask { bits }: UiMask) -> Self {
        Self { bits }
    }
}

impl From<pb::UiMask> for UiMask {
    fn from(pb::UiMask { bits }: pb::UiMask) -> Self {
        Self { bits }
    }
}

// --- Style. ---

impl From<UiLength> for pb::UiLength {
    fn from(length: UiLength) -> Self {
        let kind = match length {
            UiLength::Auto => ui_length::Kind::Auto(pb::Empty {}),
            UiLength::Px(px) => ui_length::Kind::Px(px),
            UiLength::Fraction(fraction) => ui_length::Kind::Fraction(fraction),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::UiLength> for UiLength {
    type Error = WireError;

    fn try_from(pb::UiLength { kind }: pb::UiLength) -> Result<Self, WireError> {
        Ok(match required(kind, "UiLength.kind")? {
            ui_length::Kind::Auto(pb::Empty {}) => Self::Auto,
            ui_length::Kind::Px(px) => Self::Px(px),
            ui_length::Kind::Fraction(fraction) => Self::Fraction(fraction),
        })
    }
}

impl From<UiFontFamily> for pb::UiFontFamily {
    fn from(family: UiFontFamily) -> Self {
        let kind = match family {
            UiFontFamily::Generic(generic) => {
                ui_font_family::Kind::Generic(pb::UiGenericFamily::from(generic) as i32)
            }
            UiFontFamily::Name(name) => ui_font_family::Kind::Name(name),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::UiFontFamily> for UiFontFamily {
    type Error = WireError;

    fn try_from(pb::UiFontFamily { kind }: pb::UiFontFamily) -> Result<Self, WireError> {
        Ok(match required(kind, "UiFontFamily.kind")? {
            ui_font_family::Kind::Generic(value) => {
                Self::Generic(ui_generic_family(value, "UiFontFamily.generic")?)
            }
            ui_font_family::Kind::Name(name) => Self::Name(name),
        })
    }
}

impl From<UiStop> for pb::UiStop {
    fn from(UiStop { offset, color }: UiStop) -> Self {
        Self { offset, color }
    }
}

impl From<pb::UiStop> for UiStop {
    fn from(pb::UiStop { offset, color }: pb::UiStop) -> Self {
        Self { offset, color }
    }
}

impl From<UiRadial> for pb::UiRadial {
    fn from(UiRadial { center, radius }: UiRadial) -> Self {
        Self {
            center: wire(center),
            radius,
        }
    }
}

impl From<pb::UiRadial> for UiRadial {
    fn from(pb::UiRadial { center, radius }: pb::UiRadial) -> Self {
        Self {
            center: center.map(Into::into),
            radius,
        }
    }
}

impl From<UiGradient> for pb::UiGradient {
    fn from(UiGradient { shape, stops }: UiGradient) -> Self {
        Self {
            shape: shape.map(|shape| match shape {
                UiGradientShape::LinearDegrees(degrees) => {
                    ui_gradient::Shape::LinearDegrees(degrees)
                }
                UiGradientShape::Radial(radial) => ui_gradient::Shape::Radial(radial.into()),
            }),
            stops: stops.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<pb::UiGradient> for UiGradient {
    fn from(pb::UiGradient { shape, stops }: pb::UiGradient) -> Self {
        Self {
            shape: shape.map(|shape| match shape {
                ui_gradient::Shape::LinearDegrees(degrees) => {
                    UiGradientShape::LinearDegrees(degrees)
                }
                ui_gradient::Shape::Radial(radial) => UiGradientShape::Radial(radial.into()),
            }),
            stops: stops.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<UiImageFill> for pb::UiImageFill {
    fn from(
        UiImageFill {
            image_key,
            anchor,
            fit,
            opacity,
        }: UiImageFill,
    ) -> Self {
        Self {
            image_key,
            anchor: anchor.map(|a| pb::UiAnchor::from(a) as i32),
            fit: fit.map(|f| pb::UiFit::from(f) as i32),
            opacity,
        }
    }
}

impl TryFrom<pb::UiImageFill> for UiImageFill {
    type Error = WireError;

    fn try_from(
        pb::UiImageFill {
            image_key,
            anchor,
            fit,
            opacity,
        }: pb::UiImageFill,
    ) -> Result<Self, WireError> {
        Ok(Self {
            image_key,
            anchor: optional(anchor, ui_anchor, "UiImageFill.anchor")?,
            fit: optional(fit, ui_fit, "UiImageFill.fit")?,
            opacity,
        })
    }
}

impl From<UiFill> for pb::UiFill {
    fn from(fill: UiFill) -> Self {
        let kind = match fill {
            UiFill::Solid(color) => ui_fill::Kind::Solid(color),
            UiFill::Gradient(gradient) => ui_fill::Kind::Gradient(gradient.into()),
            UiFill::Image(image) => ui_fill::Kind::Image(image.into()),
            UiFill::Shader(UiShaderFill {
                key,
                params,
                animated,
            }) => ui_fill::Kind::ShaderFill(pb::UiShaderFill {
                key,
                params,
                animated,
            }),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::UiFill> for UiFill {
    type Error = WireError;

    fn try_from(pb::UiFill { kind }: pb::UiFill) -> Result<Self, WireError> {
        Ok(match required(kind, "UiFill.kind")? {
            ui_fill::Kind::Solid(color) => Self::Solid(color),
            ui_fill::Kind::Gradient(gradient) => Self::Gradient(gradient.into()),
            ui_fill::Kind::Image(image) => Self::Image(image.try_into()?),
            ui_fill::Kind::ShaderFill(pb::UiShaderFill {
                key,
                params,
                animated,
            }) => Self::Shader(UiShaderFill {
                key,
                params,
                animated,
            }),
        })
    }
}

impl From<UiBackdrop> for pb::UiBackdrop {
    fn from(
        UiBackdrop {
            blur_radius,
            saturation,
            tint,
            under_client,
        }: UiBackdrop,
    ) -> Self {
        Self {
            blur_radius,
            saturation,
            tint,
            under_client,
        }
    }
}

impl From<pb::UiBackdrop> for UiBackdrop {
    fn from(
        pb::UiBackdrop {
            blur_radius,
            saturation,
            tint,
            under_client,
        }: pb::UiBackdrop,
    ) -> Self {
        Self {
            blur_radius,
            saturation,
            tint,
            under_client,
        }
    }
}

impl From<UiShadow> for pb::UiShadow {
    fn from(
        UiShadow {
            color,
            radius,
            offset_x,
            offset_y,
            spread,
            blend,
        }: UiShadow,
    ) -> Self {
        Self {
            color,
            radius,
            offset_x,
            offset_y,
            spread,
            blend: blend.map(|b| pb::UiBlend::from(b) as i32),
        }
    }
}

impl TryFrom<pb::UiShadow> for UiShadow {
    type Error = WireError;

    fn try_from(
        pb::UiShadow {
            color,
            radius,
            offset_x,
            offset_y,
            spread,
            blend,
        }: pb::UiShadow,
    ) -> Result<Self, WireError> {
        Ok(Self {
            color,
            radius,
            offset_x,
            offset_y,
            spread,
            blend: optional(blend, ui_blend, "UiShadow.blend")?,
        })
    }
}

impl From<UiTextShadow> for pb::UiTextShadow {
    fn from(
        UiTextShadow {
            color,
            radius,
            offset_x,
            offset_y,
            spread,
            blend,
        }: UiTextShadow,
    ) -> Self {
        Self {
            color,
            radius,
            offset_x,
            offset_y,
            spread,
            blend: blend.map(|b| pb::UiBlend::from(b) as i32),
        }
    }
}

impl TryFrom<pb::UiTextShadow> for UiTextShadow {
    type Error = WireError;

    fn try_from(
        pb::UiTextShadow {
            color,
            radius,
            offset_x,
            offset_y,
            spread,
            blend,
        }: pb::UiTextShadow,
    ) -> Result<Self, WireError> {
        Ok(Self {
            color,
            radius,
            offset_x,
            offset_y,
            spread,
            blend: optional(blend, ui_blend, "UiTextShadow.blend")?,
        })
    }
}

impl From<UiStyle> for pb::UiStyle {
    fn from(
        UiStyle {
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
            text_shadows,
            offset,
            scale,
            rotation,
            origin,
            fill,
            backdrop,
            shadows,
            blend,
        }: UiStyle,
    ) -> Self {
        Self {
            direction: direction.map(|v| pb::UiDirection::from(v) as i32),
            align_items: align_items.map(|v| pb::UiAlign::from(v) as i32),
            justify_content: justify_content.map(|v| pb::UiJustify::from(v) as i32),
            gap,
            padding: wire(padding),
            margin: wire(margin),
            width: wire(width),
            height: wire(height),
            min_width: wire(min_width),
            min_height: wire(min_height),
            max_width: wire(max_width),
            max_height: wire(max_height),
            grow,
            shrink,
            border_width,
            border_color,
            corner_radius,
            opacity,
            font_family: wire(font_family),
            font_size,
            font_weight,
            color,
            text_align: text_align.map(|v| pb::UiTextAlign::from(v) as i32),
            overflow: overflow.map(|v| pb::UiOverflow::from(v) as i32),
            text_shadows: text_shadows.map(|items| pb::UiTextShadows {
                items: items.into_iter().map(Into::into).collect(),
            }),
            offset: wire(offset),
            scale: wire(scale),
            rotation,
            origin: wire(origin),
            fill: wire(fill),
            backdrop: wire(backdrop),
            shadows: shadows.map(|items| pb::UiShadows {
                items: items.into_iter().map(Into::into).collect(),
            }),
            blend: blend.map(|v| pb::UiBlend::from(v) as i32),
        }
    }
}

impl TryFrom<pb::UiStyle> for UiStyle {
    type Error = WireError;

    fn try_from(
        pb::UiStyle {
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
            text_shadows,
            offset,
            scale,
            rotation,
            origin,
            fill,
            backdrop,
            shadows,
            blend,
        }: pb::UiStyle,
    ) -> Result<Self, WireError> {
        Ok(Self {
            direction: optional(direction, ui_direction, "UiStyle.direction")?,
            align_items: optional(align_items, ui_align, "UiStyle.align_items")?,
            justify_content: optional(justify_content, ui_justify, "UiStyle.justify_content")?,
            gap,
            padding: padding.map(Into::into),
            margin: margin.map(Into::into),
            width: read(width)?,
            height: read(height)?,
            min_width: read(min_width)?,
            min_height: read(min_height)?,
            max_width: read(max_width)?,
            max_height: read(max_height)?,
            grow,
            shrink,
            border_width,
            border_color,
            corner_radius,
            opacity,
            font_family: read(font_family)?,
            font_size,
            font_weight,
            color,
            text_align: optional(text_align, ui_text_align, "UiStyle.text_align")?,
            overflow: optional(overflow, ui_overflow, "UiStyle.overflow")?,
            text_shadows: text_shadows
                .map(|pb::UiTextShadows { items }| each(items))
                .transpose()?,
            offset: offset.map(Into::into),
            scale: scale.map(Into::into),
            rotation,
            origin: origin.map(Into::into),
            fill: read(fill)?,
            backdrop: backdrop.map(Into::into),
            shadows: shadows
                .map(|pb::UiShadows { items }| each(items))
                .transpose()?,
            blend: optional(blend, ui_blend, "UiStyle.blend")?,
        })
    }
}

// --- State. ---

impl From<UiMatcher> for pb::UiMatcher {
    fn from(
        UiMatcher {
            field,
            kind,
            pattern,
        }: UiMatcher,
    ) -> Self {
        Self {
            field: pb::UiMatchField::from(field) as i32,
            kind: pb::UiMatchKind::from(kind) as i32,
            pattern,
        }
    }
}

impl TryFrom<pb::UiMatcher> for UiMatcher {
    type Error = WireError;

    fn try_from(
        pb::UiMatcher {
            field,
            kind,
            pattern,
        }: pb::UiMatcher,
    ) -> Result<Self, WireError> {
        Ok(Self {
            field: ui_match_field(field, "UiMatcher.field")?,
            kind: ui_match_kind(kind, "UiMatcher.kind")?,
            pattern,
        })
    }
}

impl From<UiAtom> for pb::UiAtom {
    fn from(atom: UiAtom) -> Self {
        let kind = match atom {
            UiAtom::State(state) => ui_atom::Kind::State(pb::UiStateAtom::from(state) as i32),
            UiAtom::Matcher(matcher) => ui_atom::Kind::Matcher(matcher.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::UiAtom> for UiAtom {
    type Error = WireError;

    fn try_from(pb::UiAtom { kind }: pb::UiAtom) -> Result<Self, WireError> {
        Ok(match required(kind, "UiAtom.kind")? {
            ui_atom::Kind::State(value) => Self::State(ui_state_atom(value, "UiAtom.state")?),
            ui_atom::Kind::Matcher(matcher) => Self::Matcher(matcher.try_into()?),
        })
    }
}

impl From<UiStateSpace> for pb::UiStateSpace {
    fn from(UiStateSpace { atoms }: UiStateSpace) -> Self {
        Self {
            atoms: atoms.into_iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<pb::UiStateSpace> for UiStateSpace {
    type Error = WireError;

    fn try_from(pb::UiStateSpace { atoms }: pb::UiStateSpace) -> Result<Self, WireError> {
        Ok(Self {
            atoms: each(atoms)?,
        })
    }
}

impl From<UiCase> for pb::UiCase {
    fn from(UiCase { when, style }: UiCase) -> Self {
        Self {
            when: Some(when.into()),
            style: Some(style.into()),
        }
    }
}

impl TryFrom<pb::UiCase> for UiCase {
    type Error = WireError;

    fn try_from(pb::UiCase { when, style }: pb::UiCase) -> Result<Self, WireError> {
        Ok(Self {
            when: required(when, "UiCase.when")?.into(),
            style: required(style, "UiCase.style")?.try_into()?,
        })
    }
}

impl From<UiInsetsCase> for pb::UiInsetsCase {
    fn from(UiInsetsCase { when, insets }: UiInsetsCase) -> Self {
        Self {
            when: Some(when.into()),
            insets: Some(insets.into()),
        }
    }
}

impl TryFrom<pb::UiInsetsCase> for UiInsetsCase {
    type Error = WireError;

    fn try_from(pb::UiInsetsCase { when, insets }: pb::UiInsetsCase) -> Result<Self, WireError> {
        Ok(Self {
            when: required(when, "UiInsetsCase.when")?.into(),
            insets: required(insets, "UiInsetsCase.insets")?.into(),
        })
    }
}

impl From<UiRebuildInputs> for pb::UiRebuildInputs {
    fn from(
        UiRebuildInputs {
            atoms,
            title,
            app_id,
        }: UiRebuildInputs,
    ) -> Self {
        Self {
            atoms: atoms.into_iter().map(Into::into).collect(),
            title,
            app_id,
        }
    }
}

impl TryFrom<pb::UiRebuildInputs> for UiRebuildInputs {
    type Error = WireError;

    fn try_from(
        pb::UiRebuildInputs {
            atoms,
            title,
            app_id,
        }: pb::UiRebuildInputs,
    ) -> Result<Self, WireError> {
        Ok(Self {
            atoms: each(atoms)?,
            title,
            app_id,
        })
    }
}

impl From<UiStateNotice> for pb::UiStateNotice {
    fn from(
        UiStateNotice {
            slot,
            window,
            atoms,
            revision,
            rebuild_id,
        }: UiStateNotice,
    ) -> Self {
        Self {
            slot: Some(slot.into()),
            window: Some(window.into()),
            atoms,
            revision,
            rebuild_id,
        }
    }
}

impl TryFrom<pb::UiStateNotice> for UiStateNotice {
    type Error = WireError;

    fn try_from(
        pb::UiStateNotice {
            slot,
            window,
            atoms,
            revision,
            rebuild_id,
        }: pb::UiStateNotice,
    ) -> Result<Self, WireError> {
        Ok(Self {
            slot: required(slot, "UiStateNotice.slot")?.into(),
            window: required(window, "UiStateNotice.window")?.into(),
            atoms,
            revision,
            rebuild_id,
        })
    }
}

// --- Motion, animation, bindings. ---

impl From<UiMotionValue> for pb::UiMotionValue {
    fn from(value: UiMotionValue) -> Self {
        let kind = match value {
            UiMotionValue::Offset(offset) => ui_motion_value::Kind::Offset(offset.into()),
            UiMotionValue::Scale(scale) => ui_motion_value::Kind::Scale(scale.into()),
            UiMotionValue::Rotation(degrees) => ui_motion_value::Kind::Rotation(degrees),
            UiMotionValue::Opacity(opacity) => ui_motion_value::Kind::Opacity(opacity),
            UiMotionValue::Tint(tint) => ui_motion_value::Kind::Tint(tint),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::UiMotionValue> for UiMotionValue {
    type Error = WireError;

    fn try_from(pb::UiMotionValue { kind }: pb::UiMotionValue) -> Result<Self, WireError> {
        Ok(match required(kind, "UiMotionValue.kind")? {
            ui_motion_value::Kind::Offset(offset) => Self::Offset(offset.into()),
            ui_motion_value::Kind::Scale(scale) => Self::Scale(scale.into()),
            ui_motion_value::Kind::Rotation(degrees) => Self::Rotation(degrees),
            ui_motion_value::Kind::Opacity(opacity) => Self::Opacity(opacity),
            ui_motion_value::Kind::Tint(tint) => Self::Tint(tint),
        })
    }
}

impl From<UiSegment> for pb::UiSegment {
    fn from(
        UiSegment {
            delay_ms,
            duration_ms,
            value,
            curve,
        }: UiSegment,
    ) -> Self {
        Self {
            delay_ms,
            duration_ms,
            value: Some(value.into()),
            curve: wire(curve),
        }
    }
}

impl TryFrom<pb::UiSegment> for UiSegment {
    type Error = WireError;

    fn try_from(
        pb::UiSegment {
            delay_ms,
            duration_ms,
            value,
            curve,
        }: pb::UiSegment,
    ) -> Result<Self, WireError> {
        Ok(Self {
            delay_ms,
            duration_ms,
            value: required(value, "UiSegment.value")?.try_into()?,
            curve: read(curve)?,
        })
    }
}

impl From<UiTrack> for pb::UiTrack {
    fn from(
        UiTrack {
            trigger,
            segments,
            repeat,
        }: UiTrack,
    ) -> Self {
        Self {
            trigger: pb::UiTrigger::from(trigger) as i32,
            segments: segments.into_iter().map(Into::into).collect(),
            repeat,
        }
    }
}

impl TryFrom<pb::UiTrack> for UiTrack {
    type Error = WireError;

    fn try_from(
        pb::UiTrack {
            trigger,
            segments,
            repeat,
        }: pb::UiTrack,
    ) -> Result<Self, WireError> {
        Ok(Self {
            trigger: ui_trigger(trigger, "UiTrack.trigger")?,
            segments: each(segments)?,
            repeat,
        })
    }
}

impl From<UiMotion> for pb::UiMotion {
    fn from(UiMotion { tracks }: UiMotion) -> Self {
        Self {
            tracks: tracks.into_iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<pb::UiMotion> for UiMotion {
    type Error = WireError;

    fn try_from(pb::UiMotion { tracks }: pb::UiMotion) -> Result<Self, WireError> {
        Ok(Self {
            tracks: each(tracks)?,
        })
    }
}

impl From<UiAnimation> for pb::UiAnimation {
    fn from(animation: UiAnimation) -> Self {
        let kind = match animation {
            UiAnimation::None => ui_animation::Kind::None(pb::Empty {}),
            UiAnimation::Spring(UiSpring {
                response,
                damping_fraction,
            }) => ui_animation::Kind::Spring(pb::UiSpring {
                response,
                damping_fraction,
            }),
            UiAnimation::Timed(spec) => ui_animation::Kind::Timed(spec.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::UiAnimation> for UiAnimation {
    type Error = WireError;

    fn try_from(pb::UiAnimation { kind }: pb::UiAnimation) -> Result<Self, WireError> {
        Ok(match required(kind, "UiAnimation.kind")? {
            ui_animation::Kind::None(pb::Empty {}) => Self::None,
            ui_animation::Kind::Spring(pb::UiSpring {
                response,
                damping_fraction,
            }) => Self::Spring(UiSpring {
                response,
                damping_fraction,
            }),
            ui_animation::Kind::Timed(spec) => Self::Timed(spec.try_into()?),
        })
    }
}

impl From<UiPropertyAnimation> for pb::UiPropertyAnimation {
    fn from(
        UiPropertyAnimation {
            property,
            animation,
        }: UiPropertyAnimation,
    ) -> Self {
        Self {
            property: pb::UiProperty::from(property) as i32,
            animation: Some(animation.into()),
        }
    }
}

impl TryFrom<pb::UiPropertyAnimation> for UiPropertyAnimation {
    type Error = WireError;

    fn try_from(
        pb::UiPropertyAnimation {
            property,
            animation,
        }: pb::UiPropertyAnimation,
    ) -> Result<Self, WireError> {
        Ok(Self {
            property: ui_property(property, "UiPropertyAnimation.property")?,
            animation: required(animation, "UiPropertyAnimation.animation")?.try_into()?,
        })
    }
}

impl From<UiStage> for pb::UiStage {
    fn from(stage: UiStage) -> Self {
        let kind = match stage {
            UiStage::Map(UiMap {
                in0,
                in1,
                out0,
                out1,
            }) => ui_stage::Kind::Map(pb::UiMap {
                in0,
                in1,
                out0,
                out1,
            }),
            UiStage::Clamp(UiClamp { min, max }) => ui_stage::Kind::Clamp(pb::UiClamp { min, max }),
            UiStage::Rubber(UiRubber { min, max, range }) => {
                ui_stage::Kind::Rubber(pb::UiRubber { min, max, range })
            }
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::UiStage> for UiStage {
    type Error = WireError;

    fn try_from(pb::UiStage { kind }: pb::UiStage) -> Result<Self, WireError> {
        Ok(match required(kind, "UiStage.kind")? {
            ui_stage::Kind::Map(pb::UiMap {
                in0,
                in1,
                out0,
                out1,
            }) => Self::Map(UiMap {
                in0,
                in1,
                out0,
                out1,
            }),
            ui_stage::Kind::Clamp(pb::UiClamp { min, max }) => Self::Clamp(UiClamp { min, max }),
            ui_stage::Kind::Rubber(pb::UiRubber { min, max, range }) => {
                Self::Rubber(UiRubber { min, max, range })
            }
        })
    }
}

impl From<UiBinding> for pb::UiBinding {
    fn from(
        UiBinding {
            target,
            source,
            component,
            stages,
            mix_to,
            chase,
            spin_back,
            spin_back_ms_per_degree,
        }: UiBinding,
    ) -> Self {
        Self {
            target: pb::UiBindTarget::from(target) as i32,
            source: pb::UiInteraction::from(source) as i32,
            component: pb::UiInputComponent::from(component) as i32,
            stages: stages.into_iter().map(Into::into).collect(),
            mix_to,
            chase: wire(chase),
            spin_back: wire(spin_back),
            spin_back_ms_per_degree,
        }
    }
}

impl TryFrom<pb::UiBinding> for UiBinding {
    type Error = WireError;

    fn try_from(
        pb::UiBinding {
            target,
            source,
            component,
            stages,
            mix_to,
            chase,
            spin_back,
            spin_back_ms_per_degree,
        }: pb::UiBinding,
    ) -> Result<Self, WireError> {
        Ok(Self {
            target: ui_bind_target(target, "UiBinding.target")?,
            source: ui_interaction(source, "UiBinding.source")?,
            component: ui_input_component(component, "UiBinding.component")?,
            stages: each(stages)?,
            mix_to,
            chase: read(chase)?,
            spin_back: read(spin_back)?,
            spin_back_ms_per_degree,
        })
    }
}

// --- Nodes and declarations. ---

impl From<UiText> for pb::UiText {
    fn from(text: UiText) -> Self {
        let kind = match text {
            UiText::Literal(literal) => ui_text::Kind::Literal(literal),
            UiText::WindowTitle => ui_text::Kind::WindowTitle(pb::Empty {}),
            UiText::WindowAppId => ui_text::Kind::WindowAppId(pb::Empty {}),
        };
        Self { kind: Some(kind) }
    }
}

impl From<pb::UiText> for UiText {
    fn from(pb::UiText { kind }: pb::UiText) -> Self {
        match kind {
            None => Self::Literal(String::new()),
            Some(ui_text::Kind::Literal(literal)) => Self::Literal(literal),
            Some(ui_text::Kind::WindowTitle(pb::Empty {})) => Self::WindowTitle,
            Some(ui_text::Kind::WindowAppId(pb::Empty {})) => Self::WindowAppId,
        }
    }
}

/// A node's content as the wire carries it: a box is no content at all.
fn content_of(content: UiContent) -> Option<pb::UiContent> {
    let kind = match content {
        UiContent::Box => return None,
        UiContent::Text(text) => ui_content::Kind::Text(text.into()),
        UiContent::ImageKey(key) => ui_content::Kind::ImageKey(key),
        UiContent::ClientArea => ui_content::Kind::ClientArea(pb::Empty {}),
        UiContent::Icon(icon) => ui_content::Kind::Icon(pb::UiIcon::from(icon) as i32),
        UiContent::WindowAppIcon => ui_content::Kind::WindowAppIcon(pb::Empty {}),
    };
    Some(pb::UiContent { kind: Some(kind) })
}

/// A node's content from the wire: none is a box.
fn content_from(content: Option<pb::UiContent>) -> Result<UiContent, WireError> {
    let Some(pb::UiContent { kind }) = content else {
        return Ok(UiContent::Box);
    };
    Ok(match required(kind, "UiContent.kind")? {
        ui_content::Kind::Box(pb::Empty {}) => UiContent::Box,
        ui_content::Kind::Text(text) => UiContent::Text(text.into()),
        ui_content::Kind::ImageKey(key) => UiContent::ImageKey(key),
        ui_content::Kind::ClientArea(pb::Empty {}) => UiContent::ClientArea,
        ui_content::Kind::Icon(value) => UiContent::Icon(ui_icon(value, "UiContent.icon")?),
        ui_content::Kind::WindowAppIcon(pb::Empty {}) => UiContent::WindowAppIcon,
    })
}

impl From<UiNode> for pb::UiNode {
    fn from(
        UiNode {
            id,
            role,
            edges,
            children,
            content,
            style,
            hover,
            pressed,
            edge_band,
            motion,
            cases,
            present,
            animation,
            animations,
            bindings,
        }: UiNode,
    ) -> Self {
        Self {
            id: Some(id.into()),
            role: role.map(|r| pb::UiRole::from(r) as i32),
            edges: wire(edges),
            children: children.into_iter().map(Into::into).collect(),
            content: content_of(content),
            style: wire(style),
            hover: wire(hover),
            pressed: wire(pressed),
            edge_band,
            motion: wire(motion),
            cases: cases.into_iter().map(Into::into).collect(),
            present: wire(present),
            animation: wire(animation),
            animations: animations.into_iter().map(Into::into).collect(),
            bindings: bindings.into_iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<pb::UiNode> for UiNode {
    type Error = WireError;

    fn try_from(
        pb::UiNode {
            id,
            role,
            edges,
            children,
            content,
            style,
            hover,
            pressed,
            edge_band,
            motion,
            cases,
            present,
            animation,
            animations,
            bindings,
        }: pb::UiNode,
    ) -> Result<Self, WireError> {
        Ok(Self {
            id: required(id, "UiNode.id")?.into(),
            role: optional(role, ui_role, "UiNode.role")?,
            edges: edges.map(Into::into),
            children: each(children)?,
            content: content_from(content)?,
            style: read(style)?,
            hover: read(hover)?,
            pressed: read(pressed)?,
            edge_band,
            motion: read(motion)?,
            cases: each(cases)?,
            present: present.map(Into::into),
            animation: read(animation)?,
            animations: each(animations)?,
            bindings: each(bindings)?,
        })
    }
}

impl From<UiDecoration> for pb::UiDecoration {
    fn from(
        UiDecoration {
            window_match,
            insets,
            root,
            space,
            insets_cases,
            default_package,
            rebuild_on,
        }: UiDecoration,
    ) -> Self {
        Self {
            r#match: wire(window_match),
            insets: wire(insets),
            root: Some(root.into()),
            space: wire(space),
            insets_cases: insets_cases.into_iter().map(Into::into).collect(),
            default_package,
            rebuild_on: wire(rebuild_on),
        }
    }
}

impl TryFrom<pb::UiDecoration> for UiDecoration {
    type Error = WireError;

    fn try_from(
        pb::UiDecoration {
            r#match,
            insets,
            root,
            space,
            insets_cases,
            default_package,
            rebuild_on,
        }: pb::UiDecoration,
    ) -> Result<Self, WireError> {
        Ok(Self {
            window_match: read(r#match)?,
            insets: insets.map(Into::into),
            root: required(root, "UiDecoration.root")?.try_into()?,
            space: read(space)?,
            insets_cases: each(insets_cases)?,
            default_package,
            rebuild_on: read(rebuild_on)?,
        })
    }
}

impl From<UiDeclare> for pb::UiDeclare {
    fn from(
        UiDeclare {
            slot,
            kind,
            revision,
        }: UiDeclare,
    ) -> Self {
        Self {
            slot: Some(slot.into()),
            kind: kind.map(|kind| match kind {
                UiSlotKind::Decoration(decoration) => {
                    ui_declare::Kind::Decoration(decoration.into())
                }
            }),
            revision,
        }
    }
}

impl TryFrom<pb::UiDeclare> for UiDeclare {
    type Error = WireError;

    fn try_from(
        pb::UiDeclare {
            slot,
            kind,
            revision,
        }: pb::UiDeclare,
    ) -> Result<Self, WireError> {
        Ok(Self {
            slot: required(slot, "UiDeclare.slot")?.into(),
            kind: kind
                .map(|kind| match kind {
                    ui_declare::Kind::Decoration(decoration) => {
                        decoration.try_into().map(UiSlotKind::Decoration)
                    }
                })
                .transpose()?,
            revision,
        })
    }
}

// --- Patches. ---

impl From<UiOp> for pb::UiOp {
    fn from(op: UiOp) -> Self {
        let kind = match op {
            UiOp::Replace(node) => ui_op::Kind::Replace(node.into()),
            UiOp::Insert(UiInsert {
                parent,
                index,
                node,
            }) => ui_op::Kind::Insert(pb::UiInsert {
                parent: Some(parent.into()),
                index,
                node: Some(node.into()),
            }),
            UiOp::Remove(id) => ui_op::Kind::Remove(id.into()),
            UiOp::SetStyle(UiSetStyle { id, state, style }) => {
                ui_op::Kind::SetStyle(pb::UiSetStyle {
                    id: Some(id.into()),
                    state: pb::UiStyleState::from(state) as i32,
                    style: wire(style),
                })
            }
            UiOp::SetText(UiSetText { id, text }) => ui_op::Kind::SetText(pb::UiSetText {
                id: Some(id.into()),
                text: Some(text.into()),
            }),
            UiOp::SetInsets(UiSetInsets { insets, cases }) => {
                ui_op::Kind::SetInsets(pb::UiSetInsets {
                    insets: Some(insets.into()),
                    cases: cases.into_iter().map(Into::into).collect(),
                })
            }
            UiOp::SetMotion(UiSetMotion { id, motion }) => {
                ui_op::Kind::SetMotion(pb::UiSetMotion {
                    id: Some(id.into()),
                    motion: wire(motion),
                })
            }
            UiOp::UpdateNode(node) => ui_op::Kind::UpdateNode(node.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::UiOp> for UiOp {
    type Error = WireError;

    fn try_from(pb::UiOp { kind }: pb::UiOp) -> Result<Self, WireError> {
        Ok(match required(kind, "UiOp.kind")? {
            ui_op::Kind::Replace(node) => Self::Replace(node.try_into()?),
            ui_op::Kind::Insert(pb::UiInsert {
                parent,
                index,
                node,
            }) => Self::Insert(UiInsert {
                parent: required(parent, "UiInsert.parent")?.into(),
                index,
                node: required(node, "UiInsert.node")?.try_into()?,
            }),
            ui_op::Kind::Remove(id) => Self::Remove(id.into()),
            ui_op::Kind::SetStyle(pb::UiSetStyle { id, state, style }) => {
                Self::SetStyle(UiSetStyle {
                    id: required(id, "UiSetStyle.id")?.into(),
                    state: ui_style_state(state, "UiSetStyle.state")?,
                    style: read(style)?,
                })
            }
            ui_op::Kind::SetText(pb::UiSetText { id, text }) => Self::SetText(UiSetText {
                id: required(id, "UiSetText.id")?.into(),
                text: required(text, "UiSetText.text")?.into(),
            }),
            ui_op::Kind::SetInsets(pb::UiSetInsets { insets, cases }) => {
                Self::SetInsets(UiSetInsets {
                    insets: required(insets, "UiSetInsets.insets")?.into(),
                    cases: each(cases)?,
                })
            }
            ui_op::Kind::SetMotion(pb::UiSetMotion { id, motion }) => {
                Self::SetMotion(UiSetMotion {
                    id: required(id, "UiSetMotion.id")?.into(),
                    motion: read(motion)?,
                })
            }
            ui_op::Kind::UpdateNode(node) => Self::UpdateNode(node.try_into()?),
        })
    }
}

impl From<UiPatch> for pb::UiPatch {
    fn from(
        UiPatch {
            slot,
            ops,
            window,
            revision,
            rebuild_id,
        }: UiPatch,
    ) -> Self {
        Self {
            slot: Some(slot.into()),
            ops: ops.into_iter().map(Into::into).collect(),
            window: wire(window),
            revision,
            rebuild_id,
        }
    }
}

impl TryFrom<pb::UiPatch> for UiPatch {
    type Error = WireError;

    fn try_from(
        pb::UiPatch {
            slot,
            ops,
            window,
            revision,
            rebuild_id,
        }: pb::UiPatch,
    ) -> Result<Self, WireError> {
        Ok(Self {
            slot: required(slot, "UiPatch.slot")?.into(),
            ops: each(ops)?,
            window: window.map(Into::into),
            revision,
            rebuild_id,
        })
    }
}

impl From<UiEvent> for pb::UiEvent {
    fn from(
        UiEvent {
            slot,
            window,
            node,
            kind,
            button,
            revision,
        }: UiEvent,
    ) -> Self {
        Self {
            slot: Some(slot.into()),
            window: Some(window.into()),
            node: Some(node.into()),
            kind: pb::UiEventKind::from(kind) as i32,
            button,
            revision,
        }
    }
}

impl TryFrom<pb::UiEvent> for UiEvent {
    type Error = WireError;

    fn try_from(
        pb::UiEvent {
            slot,
            window,
            node,
            kind,
            button,
            revision,
        }: pb::UiEvent,
    ) -> Result<Self, WireError> {
        Ok(Self {
            slot: required(slot, "UiEvent.slot")?.into(),
            window: required(window, "UiEvent.window")?.into(),
            node: required(node, "UiEvent.node")?.into(),
            kind: ui_event_kind(kind, "UiEvent.kind")?,
            button,
            revision,
        })
    }
}

// --- Images and the taskbar's requests. ---

impl From<DeclareImage> for pb::DeclareImage {
    fn from(
        DeclareImage {
            key,
            width,
            height,
            scale120,
            rgba,
        }: DeclareImage,
    ) -> Self {
        Self {
            key,
            width,
            height,
            scale120,
            rgba,
        }
    }
}

impl From<pb::DeclareImage> for DeclareImage {
    fn from(
        pb::DeclareImage {
            key,
            width,
            height,
            scale120,
            rgba,
        }: pb::DeclareImage,
    ) -> Self {
        Self {
            key,
            width,
            height,
            scale120,
            rgba,
        }
    }
}

impl From<ToplevelRequest> for pb::ToplevelRequest {
    fn from(ToplevelRequest { id, action }: ToplevelRequest) -> Self {
        let kind = match action {
            ToplevelAction::Activate => toplevel_action::Kind::Activate(pb::Empty {}),
            ToplevelAction::Close => toplevel_action::Kind::Close(pb::Empty {}),
            ToplevelAction::SetMinimized(minimized) => {
                toplevel_action::Kind::SetMinimized(minimized)
            }
            ToplevelAction::SetMaximized(maximized) => {
                toplevel_action::Kind::SetMaximized(maximized)
            }
            ToplevelAction::SetFullscreen(FullscreenAction { fullscreen, output }) => {
                toplevel_action::Kind::SetFullscreen(pb::FullscreenAction {
                    fullscreen,
                    output: wire(output),
                })
            }
        };
        Self {
            id: Some(id.into()),
            action: Some(pb::ToplevelAction { kind: Some(kind) }),
        }
    }
}

impl TryFrom<pb::ToplevelRequest> for ToplevelRequest {
    type Error = WireError;

    fn try_from(
        pb::ToplevelRequest { id, action }: pb::ToplevelRequest,
    ) -> Result<Self, WireError> {
        let pb::ToplevelAction { kind } = required(action, "ToplevelRequest.action")?;
        let action = match required(kind, "ToplevelAction.kind")? {
            toplevel_action::Kind::Activate(pb::Empty {}) => ToplevelAction::Activate,
            toplevel_action::Kind::Close(pb::Empty {}) => ToplevelAction::Close,
            toplevel_action::Kind::SetMinimized(minimized) => {
                ToplevelAction::SetMinimized(minimized)
            }
            toplevel_action::Kind::SetMaximized(maximized) => {
                ToplevelAction::SetMaximized(maximized)
            }
            toplevel_action::Kind::SetFullscreen(pb::FullscreenAction { fullscreen, output }) => {
                ToplevelAction::SetFullscreen(FullscreenAction {
                    fullscreen,
                    output: output.map(Into::into),
                })
            }
        };
        Ok(Self {
            id: required(id, "ToplevelRequest.id")?.into(),
            action,
        })
    }
}
