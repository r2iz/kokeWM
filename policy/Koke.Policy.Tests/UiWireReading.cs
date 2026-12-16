// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// UI commands read back from the wire into the SDK's types, as the tests' oracle
/// (the host only writes them): a fixture's command read here and written by
/// <see cref="WireMapping"/> is the same message when the SDK's types hold all of it. A mask
/// that is not the contract's 32 bytes has no SDK value (<see cref="Unrepresentable"/>).
/// </summary>
static class UiWireReading
{
    /// <summary>The wire holds what the SDK's types cannot (a mask of another length than 32 bytes).</summary>
    public sealed class Unrepresentable(string what) : Exception(what);

    public static Sdk.Command ToSdk(W.Command command) => command.KindCase switch
    {
        W.Command.KindOneofCase.UiDeclare => new Sdk.Command.UiDeclare(
            Slot(command.UiDeclare.Slot), command.UiDeclare.Revision,
            command.UiDeclare.KindCase == W.UiDeclare.KindOneofCase.Decoration ? ToSdk(command.UiDeclare.Decoration) : null),
        W.Command.KindOneofCase.UiPatch => new Sdk.Command.UiPatch(
            Slot(command.UiPatch.Slot), command.UiPatch.Revision, [.. command.UiPatch.Ops.Select(ToSdk)])
        {
            Window = command.UiPatch.Window is { } window ? WireMapping.ToSdk(window) : null,
            RebuildId = command.UiPatch.HasRebuildId ? command.UiPatch.RebuildId : null,
        },
        W.Command.KindOneofCase.DeclareCursor => ToSdk(command.DeclareCursor),
        _ => throw new ArgumentException($"no UI command: {command.KindCase}", nameof(command)),
    };

    // A cursor without a look is forgotten (the rest is not read).
    static Sdk.Command.DeclareCursor ToSdk(W.DeclareCursor d) => new(
        new Sdk.CursorId(d.Id?.Value ?? 0),
        d.Look is not { } look ? null : new Sdk.CursorDecl(
            look.KindCase switch
            {
                W.CursorLook.KindOneofCase.Image => new Sdk.CursorLook.Image(Key(look.Image)),
                W.CursorLook.KindOneofCase.Tree => new Sdk.CursorLook.Tree(ToSdk(look.Tree)),
                _ => throw new Unrepresentable("a cursor's look of no kind"),
            },
            new Sdk.Point(d.Hotspot?.X ?? 0, d.Hotspot?.Y ?? 0),
            d.Scope?.KindCase switch
            {
                W.CursorScope.KindOneofCase.Everywhere => new Sdk.CursorScope.Everywhere(),
                W.CursorScope.KindOneofCase.Windows => new Sdk.CursorScope.Windows(new Sdk.WindowMatch { AppId = d.Scope.Windows.AppId, Roles = [.. d.Scope.Windows.Roles.Select(r => (Sdk.WindowRole)r)] }),
                W.CursorScope.KindOneofCase.Hover => new Sdk.CursorScope.Hover(Slot(d.Scope.Hover.Slot), Node(d.Scope.Hover.Node)),
                _ => throw new Unrepresentable("a cursor's scope of no kind"),
            },
            (Sdk.CursorForm)d.Form)
        {
            Brightness = d.Brightness,
        });

    static Sdk.UiSlotId Slot(W.UiSlotId? slot) => new(slot?.Value ?? 0);

    static Sdk.UiNodeId Node(W.UiNodeId? node) => new(node?.Value ?? 0);

    static Sdk.UiImageKey Key(Google.Protobuf.ByteString key) => new([.. key.Span]);

    static Sdk.UiDecoration ToSdk(W.UiDecoration d) => new()
    {
        Root = ToSdk(d.Root ?? new W.UiNode()),
        Match = d.Match is { } m ? new Sdk.WindowMatch { AppId = m.AppId, Roles = [.. m.Roles.Select(r => (Sdk.WindowRole)r)] } : null,
        Insets = d.Insets is { } i ? Insets(i) : null,
        Space = d.Space is { } s ? new Sdk.UiStateSpace([.. s.Atoms.Select(ToSdk)]) : null,
        InsetsCases = [.. d.InsetsCases.Select(c => new Sdk.UiInsetsCase(Mask(c.When), Insets(c.Insets ?? new W.UiInsets())))],
        DefaultPackage = d.DefaultPackage,
        RebuildOn = d.RebuildOn is { } r ? new Sdk.UiRebuildInputs { Atoms = [.. r.Atoms.Select(ToSdk)], Title = r.Title, AppId = r.AppId } : null,
    };

    static Sdk.UiInsets Insets(W.UiInsets i) => new(i.Top, i.Right, i.Bottom, i.Left);

    static Sdk.UiNode ToSdk(W.UiNode n) => new()
    {
        Id = Node(n.Id),
        Role = n.HasRole ? (Sdk.UiRole)n.Role : null,
        Edges = n.Edges is { } e ? new Sdk.ResizeEdges(e.Top, e.Bottom, e.Left, e.Right) : null,
        Children = [.. n.Children.Select(ToSdk)],
        Content = n.Content?.KindCase switch
        {
            null or W.UiContent.KindOneofCase.None or W.UiContent.KindOneofCase.Box => new Sdk.UiContent.Box(),
            W.UiContent.KindOneofCase.Text => new Sdk.UiContent.Text(ToSdk(n.Content.Text)),
            W.UiContent.KindOneofCase.ImageKey => new Sdk.UiContent.Image(Key(n.Content.ImageKey)),
            W.UiContent.KindOneofCase.ClientArea => new Sdk.UiContent.ClientArea(),
            W.UiContent.KindOneofCase.Icon => new Sdk.UiContent.Icon((Sdk.UiIcon)n.Content.Icon),
            W.UiContent.KindOneofCase.WindowAppIcon => new Sdk.UiContent.WindowAppIcon(),
            _ => throw new ArgumentException("no content"),
        },
        Style = n.Style is { } style ? ToSdk(style) : null,
        Hover = n.Hover is { } hover ? ToSdk(hover) : null,
        Pressed = n.Pressed is { } pressed ? ToSdk(pressed) : null,
        EdgeBand = n.HasEdgeBand ? n.EdgeBand : null,
        Motion = n.Motion is { } motion ? ToSdk(motion) : null,
        Cases = [.. n.Cases.Select(c => new Sdk.UiCase(Mask(c.When), ToSdk(c.Style ?? new W.UiStyle())))],
        Present = n.Present is { } present ? Mask(present) : null,
        Animation = n.Animation is { } animation ? ToSdk(animation) : null,
        Animations = [.. n.Animations.Select(a => new Sdk.UiPropertyAnimation((Sdk.UiProperty)a.Property, ToSdk(a.Animation ?? new W.UiAnimation())))],
        Bindings = [.. n.Bindings.Select(ToSdk)],
    };

    static Sdk.UiText ToSdk(W.UiText? t) => t?.KindCase switch
    {
        W.UiText.KindOneofCase.Literal => new Sdk.UiText.Literal(t.Literal),
        W.UiText.KindOneofCase.WindowTitle => new Sdk.UiText.WindowTitle(),
        W.UiText.KindOneofCase.WindowAppId => new Sdk.UiText.WindowAppId(),
        _ => new Sdk.UiText.Literal(""),
    };

    static Sdk.UiStyle ToSdk(W.UiStyle s) => new()
    {
        Direction = s.HasDirection ? (Sdk.UiDirection)s.Direction : null,
        AlignItems = s.HasAlignItems ? (Sdk.UiAlign)s.AlignItems : null,
        JustifyContent = s.HasJustifyContent ? (Sdk.UiJustify)s.JustifyContent : null,
        Gap = s.HasGap ? s.Gap : null,
        Padding = s.Padding is { } p ? Edges(p) : null,
        Margin = s.Margin is { } m ? Edges(m) : null,
        Width = Length(s.Width),
        Height = Length(s.Height),
        MinWidth = Length(s.MinWidth),
        MinHeight = Length(s.MinHeight),
        MaxWidth = Length(s.MaxWidth),
        MaxHeight = Length(s.MaxHeight),
        Grow = s.HasGrow ? s.Grow : null,
        Shrink = s.HasShrink ? s.Shrink : null,
        BorderWidth = s.HasBorderWidth ? s.BorderWidth : null,
        BorderColor = s.HasBorderColor ? new Sdk.UiColor(s.BorderColor) : null,
        CornerRadius = s.HasCornerRadius ? s.CornerRadius : null,
        Opacity = s.HasOpacity ? s.Opacity : null,
        FontFamily = s.FontFamily?.KindCase switch
        {
            null => null,
            W.UiFontFamily.KindOneofCase.Generic => new Sdk.UiFontFamily.Generic((Sdk.UiGenericFamily)s.FontFamily.Generic),
            W.UiFontFamily.KindOneofCase.Name => new Sdk.UiFontFamily.Named(s.FontFamily.Name),
            _ => throw new Unrepresentable("a font family of no kind"),
        },
        FontSize = s.HasFontSize ? s.FontSize : null,
        FontWeight = s.HasFontWeight ? s.FontWeight : null,
        Color = s.HasColor ? new Sdk.UiColor(s.Color) : null,
        TextAlign = s.HasTextAlign ? (Sdk.UiTextAlign)s.TextAlign : null,
        Overflow = s.HasOverflow ? (Sdk.UiOverflow)s.Overflow : null,
        Offset = s.Offset is { } o ? new Sdk.UiVec2(o.X, o.Y) : null,
        Scale = s.Scale is { } sc ? new Sdk.UiVec2(sc.X, sc.Y) : null,
        Rotation = s.HasRotation ? s.Rotation : null,
        Origin = s.Origin is { } origin ? new Sdk.UiOrigin(origin.X, origin.Y) : null,
        Fill = s.Fill is { } fill ? ToSdk(fill) : null,
        Backdrop = s.Backdrop is { } b ? new Sdk.UiBackdrop
        {
            BlurRadius = b.BlurRadius,
            Saturation = b.HasSaturation ? b.Saturation : null,
            Tint = new Sdk.UiColor(b.Tint),
            UnderClient = b.HasUnderClient ? b.UnderClient : null,
        } : null,
        Shadows = s.Shadows is { } shadows ? [.. shadows.Items.Select(ToSdk)] : null,
        Blend = s.HasBlend ? (Sdk.UiBlend)s.Blend : null,
        TextShadows = s.TextShadows is { } texts ? [.. texts.Items.Select(ToSdk)] : null,
    };

    static Sdk.UiEdges Edges(W.UiEdges e) => new(e.Top, e.Right, e.Bottom, e.Left);

    static Sdk.UiLength? Length(W.UiLength? l) => l?.KindCase switch
    {
        null => null,
        W.UiLength.KindOneofCase.Auto => new Sdk.UiLength.Auto(),
        W.UiLength.KindOneofCase.Px => new Sdk.UiLength.Px(l.Px),
        W.UiLength.KindOneofCase.Fraction => new Sdk.UiLength.Fraction(l.Fraction),
        _ => throw new Unrepresentable("a length of no kind"),
    };

    static Sdk.UiFill ToSdk(W.UiFill f) => f.KindCase switch
    {
        W.UiFill.KindOneofCase.Solid => new Sdk.UiFill.Solid(new Sdk.UiColor(f.Solid)),
        W.UiFill.KindOneofCase.Gradient => new Sdk.UiFill.Gradient([.. f.Gradient.Stops.Select(s => new Sdk.UiStop(s.Offset, new Sdk.UiColor(s.Color)))])
        {
            Shape = f.Gradient.ShapeCase switch
            {
                W.UiGradient.ShapeOneofCase.LinearDegrees => new Sdk.UiGradientShape.Linear(f.Gradient.LinearDegrees),
                W.UiGradient.ShapeOneofCase.Radial => new Sdk.UiGradientShape.Radial(f.Gradient.Radial.Radius)
                {
                    Center = f.Gradient.Radial.Center is { } c ? new Sdk.UiOrigin(c.X, c.Y) : null,
                },
                _ => null,
            },
        },
        W.UiFill.KindOneofCase.Image => new Sdk.UiFill.Image(Key(f.Image.ImageKey))
        {
            Anchor = f.Image.HasAnchor ? (Sdk.UiAnchor)f.Image.Anchor : null,
            Fit = f.Image.HasFit ? (Sdk.UiFit)f.Image.Fit : null,
            Opacity = f.Image.HasOpacity ? f.Image.Opacity : null,
        },
        _ => throw new Unrepresentable("a fill of no kind"),
    };

    static Sdk.UiShadow ToSdk(W.UiShadow s) => new()
    {
        Color = new Sdk.UiColor(s.Color),
        Radius = s.Radius,
        OffsetX = s.OffsetX,
        OffsetY = s.OffsetY,
        Spread = s.Spread,
        Blend = s.HasBlend ? (Sdk.UiBlend)s.Blend : null,
    };

    static Sdk.UiTextShadow ToSdk(W.UiTextShadow s) => new()
    {
        Color = new Sdk.UiColor(s.Color),
        Radius = s.Radius,
        OffsetX = s.OffsetX,
        OffsetY = s.OffsetY,
        Spread = s.Spread,
        Blend = s.HasBlend ? (Sdk.UiBlend)s.Blend : null,
    };

    static Sdk.UiOp ToSdk(W.UiOp op) => op.KindCase switch
    {
        W.UiOp.KindOneofCase.Replace => new Sdk.UiOp.Replace(ToSdk(op.Replace)),
        W.UiOp.KindOneofCase.Insert => new Sdk.UiOp.Insert(Node(op.Insert.Parent), op.Insert.Index, ToSdk(op.Insert.Node ?? new W.UiNode())),
        W.UiOp.KindOneofCase.Remove => new Sdk.UiOp.Remove(Node(op.Remove)),
        W.UiOp.KindOneofCase.SetStyle => new Sdk.UiOp.SetStyle(
            Node(op.SetStyle.Id), (Sdk.UiStyleState)op.SetStyle.State, op.SetStyle.Style is { } style ? ToSdk(style) : null),
        W.UiOp.KindOneofCase.SetText => new Sdk.UiOp.SetText(Node(op.SetText.Id), ToSdk(op.SetText.Text)),
        W.UiOp.KindOneofCase.SetInsets => new Sdk.UiOp.SetInsets(
            Insets(op.SetInsets.Insets ?? new W.UiInsets()),
            [.. op.SetInsets.Cases.Select(c => new Sdk.UiInsetsCase(Mask(c.When), Insets(c.Insets ?? new W.UiInsets())))]),
        W.UiOp.KindOneofCase.SetMotion => new Sdk.UiOp.SetMotion(
            Node(op.SetMotion.Id), op.SetMotion.Motion is { } motion ? ToSdk(motion) : null),
        W.UiOp.KindOneofCase.UpdateNode => new Sdk.UiOp.UpdateNode(ToSdk(op.UpdateNode)),
        _ => throw new Unrepresentable("a change of no kind"),
    };

    static Sdk.UiMotion ToSdk(W.UiMotion m) => new([.. m.Tracks.Select(t => new Sdk.UiTrack((Sdk.UiTrigger)t.Trigger, [.. t.Segments.Select(ToSdk)])
    {
        Repeat = t.HasRepeat ? t.Repeat : null,
    })]);

    static Sdk.UiSegment ToSdk(W.UiSegment s) => new(s.Value?.KindCase switch
    {
        W.UiMotionValue.KindOneofCase.Offset => new Sdk.UiMotionValue.Offset(new Sdk.UiVec2(s.Value.Offset.X, s.Value.Offset.Y)),
        W.UiMotionValue.KindOneofCase.Scale => new Sdk.UiMotionValue.Scale(new Sdk.UiVec2(s.Value.Scale.X, s.Value.Scale.Y)),
        W.UiMotionValue.KindOneofCase.Rotation => new Sdk.UiMotionValue.Rotation(s.Value.Rotation),
        W.UiMotionValue.KindOneofCase.Opacity => new Sdk.UiMotionValue.Opacity(s.Value.Opacity),
        W.UiMotionValue.KindOneofCase.Tint => new Sdk.UiMotionValue.Tint(new Sdk.UiColor(s.Value.Tint)),
        _ => throw new Unrepresentable("a segment without a value"),
    })
    {
        Delay = TimeSpan.FromMilliseconds(s.DelayMs),
        Duration = TimeSpan.FromMilliseconds(s.DurationMs),
        Curve = s.Curve is { } c ? ToSdk(c) : null,
    };

    static Sdk.Curve ToSdk(W.Curve c) => c.KindCase switch
    {
        W.Curve.KindOneofCase.Spring => new Sdk.Curve.Spring(c.Spring.Stiffness, c.Spring.Damping, c.Spring.Mass),
        W.Curve.KindOneofCase.Bezier => new Sdk.Curve.Bezier(c.Bezier.X1, c.Bezier.Y1, c.Bezier.X2, c.Bezier.Y2),
        W.Curve.KindOneofCase.Lut => new Sdk.Curve.Lut([.. c.Lut.Values]),
        _ => throw new Unrepresentable("a curve of no kind"),
    };

    static Sdk.UiAtom ToSdk(W.UiAtom a) => a.KindCase switch
    {
        W.UiAtom.KindOneofCase.State => new Sdk.UiAtom.State((Sdk.UiStateAtom)a.State),
        W.UiAtom.KindOneofCase.Matcher => new Sdk.UiAtom.Matcher((Sdk.UiMatchField)a.Matcher.Field, (Sdk.UiMatchKind)a.Matcher.Kind, a.Matcher.Pattern),
        _ => throw new Unrepresentable("an atom of no kind"),
    };

    static Sdk.UiMask Mask(W.UiMask? mask)
    {
        var bits = mask?.Bits ?? Google.Protobuf.ByteString.Empty;
        if (bits.Length != Sdk.UiMask.Combinations / 8) throw new Unrepresentable($"a mask of {bits.Length} bytes");
        return Sdk.UiMask.Of([.. Enumerable.Range(0, Sdk.UiMask.Combinations).Where(i => (bits[i / 8] & (1 << (i % 8))) != 0)]);
    }

    static Sdk.UiAnimation ToSdk(W.UiAnimation a) => a.KindCase switch
    {
        W.UiAnimation.KindOneofCase.None_ => new Sdk.UiAnimation.None(),
        W.UiAnimation.KindOneofCase.Spring => new Sdk.UiAnimation.Spring(a.Spring.Response, a.Spring.DampingFraction),
        W.UiAnimation.KindOneofCase.Timed => new Sdk.UiAnimation.Timed(
            TimeSpan.FromMilliseconds(a.Timed.DurationMs), a.Timed.Curve is { } c ? ToSdk(c) : null),
        _ => throw new Unrepresentable("an animation of no kind"),
    };

    static Sdk.UiBinding ToSdk(W.UiBinding b) => new(
        (Sdk.UiBindTarget)b.Target, (Sdk.UiInteraction)b.Source, (Sdk.UiInputComponent)b.Component,
        [.. b.Stages.Select<W.UiStage, Sdk.UiStage>(s => s.KindCase switch
        {
            W.UiStage.KindOneofCase.Map => new Sdk.UiStage.Map(s.Map.In0, s.Map.In1, s.Map.Out0, s.Map.Out1),
            W.UiStage.KindOneofCase.Clamp => new Sdk.UiStage.Clamp(s.Clamp.Min, s.Clamp.Max),
            W.UiStage.KindOneofCase.Rubber => new Sdk.UiStage.Rubber(s.Rubber.Min, s.Rubber.Max, s.Rubber.Range),
            _ => throw new Unrepresentable("a stage of no kind"),
        })])
    {
        MixTo = new Sdk.UiColor(b.MixTo),
        Chase = b.Chase is { } chase ? ToSdk(chase) : null,
        SpinBack = b.SpinBack is { } spin ? new Sdk.UiAnimation.Timed(TimeSpan.FromMilliseconds(spin.DurationMs), spin.Curve is { } c ? ToSdk(c) : null) : null,
        SpinBackMillisecondsPerDegree = b.SpinBackMsPerDegree,
    };
}
