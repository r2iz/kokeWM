// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

// Stage 3's messages (m6-stage3-freeze 1.2-1.5): the taskbars' requests, the UI tree, its
// events and the images. A box's content goes as none, as koke-policy writes it, so that the
// same declaration is the same bytes from either side.
static partial class WireMapping
{
    static Sdk.Request? ToSdk(W.ToplevelRequest request)
    {
        Sdk.ToplevelAction? action = request.Action?.KindCase switch
        {
            W.ToplevelAction.KindOneofCase.Activate => new Sdk.ToplevelAction.Activate(),
            W.ToplevelAction.KindOneofCase.Close => new Sdk.ToplevelAction.Close(),
            W.ToplevelAction.KindOneofCase.SetMinimized => new Sdk.ToplevelAction.SetMinimized(request.Action.SetMinimized),
            W.ToplevelAction.KindOneofCase.SetMaximized => new Sdk.ToplevelAction.SetMaximized(request.Action.SetMaximized),
            W.ToplevelAction.KindOneofCase.SetFullscreen => new Sdk.ToplevelAction.SetFullscreen(
                request.Action.SetFullscreen.Fullscreen,
                request.Action.SetFullscreen.Output is { } output ? ToSdk(output) : null),
            // An action newer than this host: a request of no kind it knows.
            _ => null,
        };
        return action is null ? null : new Sdk.Request.Toplevel(ToSdk(request.Id), action);
    }

    static Sdk.RefusedDeclaration ToSdk(W.RefusedDeclaration refused) => new((Sdk.DeclarationKind)refused.Kind, refused.Index, refused.Detail)
    {
        Reason = refused.HasReason ? (Sdk.DeclarationRefusal)refused.Reason : null,
        Image = refused.Image.IsEmpty ? null : ToSdkKey(refused.Image),
        Slot = refused.Slot is { } slot ? new Sdk.UiSlotId(slot.Value) : null,
        DeclaredId = refused.HasDeclaredId ? refused.DeclaredId : null,
        Shader = refused.Shader.IsEmpty ? null : ToSdkShaderKey(refused.Shader),
    };

    // A click; null for a kind of event on a node that this host does not know (an unknown
    // value drops the whole event, as an unknown kind of event is dropped).
    static Sdk.Event? ToSdk(W.UiEvent e) => e.Kind == W.UiEventKind.Click
        ? new Sdk.Event.UiClicked(new Sdk.UiSlotId(e.Slot?.Value ?? 0), ToSdk(e.Window), new Sdk.UiNodeId(e.Node?.Value ?? 0), e.Button, e.Revision)
        : null;

    static Sdk.Event ToSdk(W.UiStateNotice notice) => new Sdk.Event.UiStateNotice(
        new Sdk.UiSlotId(notice.Slot?.Value ?? 0), ToSdk(notice.Window), [.. notice.Atoms], notice.Revision, notice.RebuildId);

    static Sdk.UiImageKey ToSdkKey(ByteString key) => new([.. key.Span]);

    static ByteString ToWire(Sdk.UiImageKey key) => ByteString.CopyFrom(key.Bytes.ToArray());

    /// <summary>An image of the policy's UI as the message that sends it (stage 3).</summary>
    public static W.DeclareImage ToWire(Sdk.UiImage image) => new()
    {
        Key = ToWire(image.Key),
        Width = image.Width,
        Height = image.Height,
        Scale120 = image.Scale120,
        Rgba = ByteString.CopyFrom(image.Rgba.Span),
    };

    static W.UiDeclare ToWire(Sdk.Command.UiDeclare declare) => new()
    {
        Slot = ToWire(declare.Slot),
        Revision = declare.Revision,
        Decoration = declare.Decoration is { } decoration ? ToWire(decoration) : null,
    };

    static W.UiPatch ToWire(Sdk.Command.UiPatch patch)
    {
        var wire = new W.UiPatch
        {
            Slot = ToWire(patch.Slot),
            Ops = { patch.Ops.Select(ToWire) },
            Window = patch.Window is { } window ? ToWire(window) : null,
            Revision = patch.Revision,
        };
        if (patch.RebuildId is { } rebuild) wire.RebuildId = rebuild;
        return wire;
    }

    static W.UiSlotId ToWire(Sdk.UiSlotId slot) => new() { Value = slot.Value };

    static W.UiNodeId ToWire(Sdk.UiNodeId node) => new() { Value = node.Value };

    static W.UiDecoration ToWire(Sdk.UiDecoration decoration) => new()
    {
        Match = decoration.Match is { } match ? ToWire(match) : null,
        Insets = decoration.Insets is { } insets ? ToWire(insets) : null,
        Root = ToWire(decoration.Root),
        Space = decoration.Space is { } space ? new W.UiStateSpace { Atoms = { space.Atoms.Select(ToWire) } } : null,
        InsetsCases = { decoration.InsetsCases.Select(ToWire) },
        DefaultPackage = decoration.DefaultPackage,
        RebuildOn = decoration.RebuildOn is { } inputs
            ? new W.UiRebuildInputs { Atoms = { inputs.Atoms.Select(ToWire) }, Title = inputs.Title, AppId = inputs.AppId }
            : null,
    };

    static W.UiInsets ToWire(Sdk.UiInsets insets) => new() { Top = insets.Top, Right = insets.Right, Bottom = insets.Bottom, Left = insets.Left };

    static W.UiNode ToWire(Sdk.UiNode node)
    {
        var wire = new W.UiNode
        {
            Id = ToWire(node.Id),
            Edges = node.Edges is { } edges ? new W.ResizeEdges { Top = edges.Top, Bottom = edges.Bottom, Left = edges.Left, Right = edges.Right } : null,
            Children = { node.Children.Select(ToWire) },
            Content = ToWire(node.Content),
            Style = ToWireOrNull(node.Style),
            Hover = ToWireOrNull(node.Hover),
            Pressed = ToWireOrNull(node.Pressed),
            Motion = node.Motion is { } motion ? ToWire(motion) : null,
            Cases = { node.Cases.Select(c => new W.UiCase { When = ToWire(c.When), Style = ToWire(c.Style) }) },
            Present = node.Present is { } present ? ToWire(present) : null,
            Animation = node.Animation is { } animation ? ToWire(animation) : null,
            Animations = { node.Animations.Select(a => new W.UiPropertyAnimation { Property = (W.UiProperty)a.Property, Animation = ToWire(a.Animation) }) },
            Bindings = { node.Bindings.Select(ToWire) },
        };
        if (node.Role is { } role) wire.Role = (W.UiRole)role;
        if (node.EdgeBand is { } band) wire.EdgeBand = band;
        return wire;
    }

    static W.UiContent? ToWire(Sdk.UiContent content) => content switch
    {
        Sdk.UiContent.Box => null,
        Sdk.UiContent.Text t => new W.UiContent { Text = ToWire(t.Value) },
        Sdk.UiContent.Image i => new W.UiContent { ImageKey = ToWire(i.Key) },
        Sdk.UiContent.ClientArea => new W.UiContent { ClientArea = new W.Empty() },
        Sdk.UiContent.Icon i => new W.UiContent { Icon = (W.UiIcon)i.Value },
        Sdk.UiContent.WindowAppIcon => new W.UiContent { WindowAppIcon = new W.Empty() },
        _ => throw new ArgumentOutOfRangeException(nameof(content), content, "no content of the contract"),
    };

    static W.UiText ToWire(Sdk.UiText text) => text switch
    {
        Sdk.UiText.Literal l => new W.UiText { Literal = l.Value },
        Sdk.UiText.WindowTitle => new W.UiText { WindowTitle = new W.Empty() },
        Sdk.UiText.WindowAppId => new W.UiText { WindowAppId = new W.Empty() },
        _ => throw new ArgumentOutOfRangeException(nameof(text), text, "no text of the contract"),
    };

    static W.UiStyle? ToWireOrNull(Sdk.UiStyle? style) => style is null ? null : ToWire(style);

    static W.UiStyle ToWire(Sdk.UiStyle style)
    {
        var wire = new W.UiStyle
        {
            Padding = style.Padding is { } padding ? ToWire(padding) : null,
            Margin = style.Margin is { } margin ? ToWire(margin) : null,
            Width = ToWireOrNull(style.Width),
            Height = ToWireOrNull(style.Height),
            MinWidth = ToWireOrNull(style.MinWidth),
            MinHeight = ToWireOrNull(style.MinHeight),
            MaxWidth = ToWireOrNull(style.MaxWidth),
            MaxHeight = ToWireOrNull(style.MaxHeight),
            FontFamily = style.FontFamily switch
            {
                null => null,
                Sdk.UiFontFamily.Generic g => new W.UiFontFamily { Generic = (W.UiGenericFamily)g.Family },
                Sdk.UiFontFamily.Named n => new W.UiFontFamily { Name = n.Name },
                _ => throw new ArgumentOutOfRangeException(nameof(style), style.FontFamily, "no font family of the contract"),
            },
            Offset = style.Offset is { } offset ? ToWire(offset) : null,
            Scale = style.Scale is { } scale ? ToWire(scale) : null,
            Origin = style.Origin is { } origin ? ToWire(origin) : null,
            Fill = style.Fill is { } fill ? ToWire(fill) : null,
            Backdrop = style.Backdrop is { } backdrop ? ToWire(backdrop) : null,
            Shadows = style.Shadows is { } shadows ? new W.UiShadows { Items = { shadows.Select(ToWire) } } : null,
            TextShadows = style.TextShadows is { } texts ? new W.UiTextShadows { Items = { texts.Select(ToWire) } } : null,
        };
        if (style.Direction is { } direction) wire.Direction = (W.UiDirection)direction;
        if (style.AlignItems is { } align) wire.AlignItems = (W.UiAlign)align;
        if (style.JustifyContent is { } justify) wire.JustifyContent = (W.UiJustify)justify;
        if (style.Gap is { } gap) wire.Gap = gap;
        if (style.Grow is { } grow) wire.Grow = grow;
        if (style.Shrink is { } shrink) wire.Shrink = shrink;
        if (style.BorderWidth is { } borderWidth) wire.BorderWidth = borderWidth;
        if (style.BorderColor is { } borderColor) wire.BorderColor = borderColor.Rgba;
        if (style.CornerRadius is { } radius) wire.CornerRadius = radius;
        if (style.Opacity is { } opacity) wire.Opacity = opacity;
        if (style.FontSize is { } size) wire.FontSize = size;
        if (style.FontWeight is { } weight) wire.FontWeight = weight;
        if (style.Color is { } color) wire.Color = color.Rgba;
        if (style.TextAlign is { } textAlign) wire.TextAlign = (W.UiTextAlign)textAlign;
        if (style.Overflow is { } overflow) wire.Overflow = (W.UiOverflow)overflow;
        if (style.Rotation is { } rotation) wire.Rotation = rotation;
        if (style.Blend is { } blend) wire.Blend = (W.UiBlend)blend;
        return wire;
    }

    static W.UiEdges ToWire(Sdk.UiEdges edges) => new() { Top = edges.Top, Right = edges.Right, Bottom = edges.Bottom, Left = edges.Left };

    static W.UiLength? ToWireOrNull(Sdk.UiLength? length) => length switch
    {
        null => null,
        Sdk.UiLength.Auto => new W.UiLength { Auto = new W.Empty() },
        Sdk.UiLength.Px px => new W.UiLength { Px = px.Value },
        Sdk.UiLength.Fraction f => new W.UiLength { Fraction = f.Value },
        _ => throw new ArgumentOutOfRangeException(nameof(length), length, "no length of the contract"),
    };

    static W.UiVec2 ToWire(Sdk.UiVec2 vector) => new() { X = vector.X, Y = vector.Y };

    static W.UiOrigin ToWire(Sdk.UiOrigin origin) => new() { X = origin.X, Y = origin.Y };

    static W.UiFill ToWire(Sdk.UiFill fill)
    {
        switch (fill)
        {
            case Sdk.UiFill.Solid s:
                return new W.UiFill { Solid = s.Color.Rgba };
            case Sdk.UiFill.Gradient g:
                var gradient = new W.UiGradient { Stops = { g.Stops.Select(s => new W.UiStop { Offset = s.Offset, Color = s.Color.Rgba }) } };
                switch (g.Shape)
                {
                    case Sdk.UiGradientShape.Linear linear:
                        gradient.LinearDegrees = linear.Degrees;
                        break;
                    case Sdk.UiGradientShape.Radial radial:
                        gradient.Radial = new W.UiRadial { Center = radial.Center is { } center ? ToWire(center) : null, Radius = radial.Radius };
                        break;
                }
                return new W.UiFill { Gradient = gradient };
            case Sdk.UiFill.Image i:
                var image = new W.UiImageFill { ImageKey = ToWire(i.Key) };
                if (i.Anchor is { } anchor) image.Anchor = (W.UiAnchor)anchor;
                if (i.Fit is { } fit) image.Fit = (W.UiFit)fit;
                if (i.Opacity is { } opacity) image.Opacity = opacity;
                return new W.UiFill { Image = image };
            case Sdk.UiFill.Shader shader:
                return new W.UiFill { ShaderFill = ToWire(shader) };
            default:
                throw new ArgumentOutOfRangeException(nameof(fill), fill, "no fill of the contract");
        }
    }

    static W.UiBackdrop ToWire(Sdk.UiBackdrop backdrop)
    {
        var wire = new W.UiBackdrop { BlurRadius = backdrop.BlurRadius, Tint = backdrop.Tint.Rgba };
        if (backdrop.Saturation is { } saturation) wire.Saturation = saturation;
        if (backdrop.UnderClient is { } under) wire.UnderClient = under;
        return wire;
    }

    static W.UiShadow ToWire(Sdk.UiShadow shadow)
    {
        var wire = new W.UiShadow
        {
            Color = shadow.Color.Rgba,
            Radius = shadow.Radius,
            OffsetX = shadow.OffsetX,
            OffsetY = shadow.OffsetY,
            Spread = shadow.Spread,
        };
        if (shadow.Blend is { } blend) wire.Blend = (W.UiBlend)blend;
        return wire;
    }

    static W.UiTextShadow ToWire(Sdk.UiTextShadow shadow)
    {
        var wire = new W.UiTextShadow
        {
            Color = shadow.Color.Rgba,
            Radius = shadow.Radius,
            OffsetX = shadow.OffsetX,
            OffsetY = shadow.OffsetY,
            Spread = shadow.Spread,
        };
        if (shadow.Blend is { } blend) wire.Blend = (W.UiBlend)blend;
        return wire;
    }

    static W.UiOp ToWire(Sdk.UiOp op) => op switch
    {
        Sdk.UiOp.Replace r => new W.UiOp { Replace = ToWire(r.Node) },
        Sdk.UiOp.Insert i => new W.UiOp { Insert = new W.UiInsert { Parent = ToWire(i.Parent), Index = i.Index, Node = ToWire(i.Node) } },
        Sdk.UiOp.Remove r => new W.UiOp { Remove = ToWire(r.Id) },
        Sdk.UiOp.SetStyle s => new W.UiOp { SetStyle = new W.UiSetStyle { Id = ToWire(s.Id), State = (W.UiStyleState)s.State, Style = ToWireOrNull(s.Style) } },
        Sdk.UiOp.SetText t => new W.UiOp { SetText = new W.UiSetText { Id = ToWire(t.Id), Text = ToWire(t.Text) } },
        Sdk.UiOp.SetInsets s => new W.UiOp { SetInsets = new W.UiSetInsets { Insets = ToWire(s.Insets), Cases = { s.Cases.Select(ToWire) } } },
        Sdk.UiOp.SetMotion m => new W.UiOp { SetMotion = new W.UiSetMotion { Id = ToWire(m.Id), Motion = m.Motion is { } motion ? ToWire(motion) : null } },
        Sdk.UiOp.UpdateNode u => new W.UiOp { UpdateNode = ToWire(u.Node) },
        _ => throw new ArgumentOutOfRangeException(nameof(op), op, "no change of the contract"),
    };

    static W.UiMotion ToWire(Sdk.UiMotion motion) => new() { Tracks = { motion.Tracks.Select(ToWire) } };

    static W.UiTrack ToWire(Sdk.UiTrack track)
    {
        var wire = new W.UiTrack { Trigger = (W.UiTrigger)track.Trigger, Segments = { track.Segments.Select(ToWire) } };
        if (track.Repeat is { } repeat) wire.Repeat = repeat;
        return wire;
    }

    static W.UiSegment ToWire(Sdk.UiSegment segment) => new()
    {
        DelayMs = Milliseconds(segment.Delay),
        DurationMs = Milliseconds(segment.Duration),
        Value = segment.Value switch
        {
            Sdk.UiMotionValue.Offset o => new W.UiMotionValue { Offset = ToWire(o.Value) },
            Sdk.UiMotionValue.Scale s => new W.UiMotionValue { Scale = ToWire(s.Value) },
            Sdk.UiMotionValue.Rotation r => new W.UiMotionValue { Rotation = r.Degrees },
            Sdk.UiMotionValue.Opacity o => new W.UiMotionValue { Opacity = o.Value },
            Sdk.UiMotionValue.Tint t => new W.UiMotionValue { Tint = t.Color.Rgba },
            _ => throw new ArgumentOutOfRangeException(nameof(segment), segment.Value, "no motion value of the contract"),
        },
        Curve = segment.Curve is { } curve ? ToWire(curve) : null,
    };

    static W.UiAtom ToWire(Sdk.UiAtom atom) => atom switch
    {
        Sdk.UiAtom.State s => new W.UiAtom { State = (W.UiStateAtom)s.Value },
        Sdk.UiAtom.Matcher m => new W.UiAtom { Matcher = new W.UiMatcher { Field = (W.UiMatchField)m.Field, Kind = (W.UiMatchKind)m.Kind, Pattern = m.Pattern } },
        _ => throw new ArgumentOutOfRangeException(nameof(atom), atom, "no atom of the contract"),
    };

    // Bit i of the mask is bit i % 8 of byte i / 8 (the contract's 32 bytes).
    static W.UiMask ToWire(Sdk.UiMask mask)
    {
        var bits = new byte[Sdk.UiMask.Combinations / 8];
        foreach (int combination in mask.Members()) bits[combination / 8] |= (byte)(1 << (combination % 8));
        return new W.UiMask { Bits = ByteString.CopyFrom(bits) };
    }

    static W.UiInsetsCase ToWire(Sdk.UiInsetsCase c) => new() { When = ToWire(c.When), Insets = ToWire(c.Insets) };

    static W.UiAnimation ToWire(Sdk.UiAnimation animation) => animation switch
    {
        Sdk.UiAnimation.None => new W.UiAnimation { None = new W.Empty() },
        Sdk.UiAnimation.Spring s => new W.UiAnimation { Spring = new W.UiSpring { Response = s.Response, DampingFraction = s.DampingFraction } },
        // The contract reads a timed animation's duration and curve alone.
        Sdk.UiAnimation.Timed t => new W.UiAnimation
        {
            Timed = new W.AnimationSpec { DurationMs = Milliseconds(t.Duration), Curve = t.Curve is { } curve ? ToWire(curve) : null },
        },
        _ => throw new ArgumentOutOfRangeException(nameof(animation), animation, "no animation of the contract"),
    };

    static W.UiBinding ToWire(Sdk.UiBinding binding) => new()
    {
        Target = (W.UiBindTarget)binding.Target,
        Source = (W.UiInteraction)binding.Source,
        Component = (W.UiInputComponent)binding.Component,
        Stages = { binding.Stages.Select(ToWire) },
        MixTo = binding.MixTo.Rgba,
        Chase = binding.Chase is { } chase ? ToWire(chase) : null,
        // A spin back is an AnimationSpec of a timed animation's duration and curve alone.
        SpinBack = binding.SpinBack is { } spin ? ToWire(spin).Timed : null,
        SpinBackMsPerDegree = binding.SpinBackMillisecondsPerDegree,
    };

    static W.UiStage ToWire(Sdk.UiStage stage) => stage switch
    {
        Sdk.UiStage.Map m => new W.UiStage { Map = new W.UiMap { In0 = m.In0, In1 = m.In1, Out0 = m.Out0, Out1 = m.Out1 } },
        Sdk.UiStage.Clamp c => new W.UiStage { Clamp = new W.UiClamp { Min = c.Min, Max = c.Max } },
        Sdk.UiStage.Rubber r => new W.UiStage { Rubber = new W.UiRubber { Min = r.Min, Max = r.Max, Range = r.Range } },
        _ => throw new ArgumentOutOfRangeException(nameof(stage), stage, "no stage of the contract"),
    };
}
