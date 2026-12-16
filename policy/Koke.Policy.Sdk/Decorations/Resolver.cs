// SPDX-License-Identifier: MIT
using System.Text;

namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// What a node of a run's tree is but its style and children: what tells two combinations' nodes
/// of one structural id apart (m6-plan 4.3a's precompute conditions; hover and press too, as the
/// cases cannot change them).
/// </summary>
sealed record NodeShape(
    UiRole? Role,
    ResizeEdges? Edges,
    uint? EdgeBand,
    UiContent Content,
    UiMotion? Motion,
    UiAnimation? Animation,
    UiList<UiPropertyAnimation> Animations,
    UiList<UiBinding> Bindings,
    UiStyle? Hover,
    UiStyle? Pressed);

/// <summary>A node of one run's tree: its place among its siblings (its structural segment), shape, style and children.</summary>
sealed class BuiltNode(string segment, NodeShape shape, object?[] style, List<BuiltNode> children, Action<Changes, UiClick>? clicked)
{
    public string Segment { get; } = segment;

    public NodeShape Shape { get; } = shape;

    public object?[] Style { get; } = style;

    public List<BuiltNode> Children { get; } = children;

    public Action<Changes, UiClick>? Clicked { get; } = clicked;

    /// <summary>The nodes of its subtree.</summary>
    public int Count { get; } = 1 + children.Sum(c => c.Count);

    /// <summary>Whether <paramref name="other"/> is the same tree (its callbacks aside).</summary>
    public bool Same(BuiltNode other) =>
        Segment == other.Segment && Shape == other.Shape && StyleFields.Same(Style, other.Style)
        && Children.Count == other.Children.Count && Children.Zip(other.Children).All(p => p.First.Same(p.Second));
}

/// <summary>
/// Resolves a decoration's tree for one run (ADR-031 decision 46): each node's structural segment
/// (its key, escaped, else its type and its place among its siblings of that type), its components built,
/// its properties' values unhovered with the overrides their lambdas make, its transforms as
/// tracks and its interactions as bindings. It checks what the contract caps that one node shows.
/// </summary>
static class Resolver
{
    const int MaxDepth = 64, MaxLiteral = 4096, MaxBindings = 4, MaxTracks = 16, MaxShadows = 4, MaxTextShadows = 4;

    static readonly (Func<Element, Func<Transforms, Transforms>?> Of, UiTrigger Trigger)[] Triggers =
    [
        (e => e.OnAppear, UiTrigger.Appear),
        (e => e.OnHover, UiTrigger.HoverEnter),
        (e => e.OnHoverLost, UiTrigger.HoverLeave),
        (e => e.OnPress, UiTrigger.Press),
        (e => e.OnRelease, UiTrigger.Release),
        (e => e.OnFocus, UiTrigger.FocusGain),
        (e => e.OnFocusLost, UiTrigger.FocusLoss),
        (e => e.OnClick, UiTrigger.Click),
    ];

    /// <summary>The tree of <paramref name="decoration"/> in the run <paramref name="evaluation"/>, which must be current.</summary>
    /// <exception cref="DecorationException">The tree is not one kokeWM takes as a decoration's (an angle among them: a live cursor's alone).</exception>
    public static BuiltNode Root(DecorationComponent decoration, DecorationState state, Evaluation evaluation)
    {
        var root = decoration.BuildFor(state) ?? throw new DecorationException($"{decoration.GetType().Name}'s Build returned no tree");
        var built = Resolve(root, $"{decoration.GetType().Name}/{Segment(root, 0)}", state, evaluation, 1, cursor: false)
            ?? throw new DecorationException($"{decoration.GetType().Name}'s tree has no root in this state");
        if (ReadsAngle(built)) throw new DecorationException($"{decoration.GetType().Name}'s tree reads {CursorTree.AngleOutside} (a decoration's)");
        return built;
    }

    static bool ReadsAngle(BuiltNode node) =>
        node.Shape.Bindings.Any(b => b.Component == UiInputComponent.Angle) || node.Children.Any(ReadsAngle);

    /// <summary>The tree of <paramref name="root"/>, its paths under <paramref name="name"/>, in the run <paramref name="evaluation"/>, which must be current (a cursor's tree).</summary>
    public static BuiltNode Tree(Node root, string name, DecorationState state, Evaluation evaluation) =>
        Resolve(root, $"{name}/{Segment(root, 0)}", state, evaluation, 1, cursor: true)!;

    // A key's segment escapes the characters a path is made of (its separator '/' and a
    // variant's '~'), so that no key spells another structure's path; a key without them is as
    // it is.
    static string Segment(Node node, int ordinal) =>
        node.Key is { } key ? $"k:{key.Replace("%", "%25").Replace("/", "%2F").Replace("~", "%7E")}" : $"{node.GetType().Name}#{ordinal}";

    static BuiltNode? Resolve(Node node, string segment, DecorationState state, Evaluation evaluation, int depth, bool cursor)
    {
        while (node is Component component)
        {
            var part = component.BuildFor(state) ?? throw new DecorationException($"{component.GetType().Name}'s Build returned no tree");
            segment = $"{segment}/{Segment(part, 0)}";
            node = part;
        }
        if (!cursor && node is WindowIcon icon && (!evaluation.Stage5 || !icon.Present)) return null;
        if (depth > MaxDepth) throw new DecorationException($"a decoration's tree is at most {MaxDepth} deep");
        var element = (Element)node;
        var children = new List<BuiltNode>();
        var ordinals = new Dictionary<Type, int>();
        var keys = new HashSet<string>();
        foreach (var child in element.ChildNodes)
        {
            ArgumentNullException.ThrowIfNull(child, "a child");
            int ordinal = ordinals.GetValueOrDefault(child.GetType());
            if (child.Key is null) ordinals[child.GetType()] = ordinal + 1;
            if (Resolve(child, Segment(child, ordinal), state, evaluation, depth + 1, cursor) is not { } built) continue;
            if (child.Key is { } key && !keys.Add(key)) throw new DecorationException($"two siblings have the key \"{key}\"");
            children.Add(built);
        }
        var content = element.ContentFor(evaluation);
        if (content is UiContent.Text { Value: UiText.Literal { Value: var text } } && Encoding.UTF8.GetByteCount(text) > MaxLiteral)
            throw new DecorationException($"a text is at most {MaxLiteral} bytes");
        var style = new Styles();
        var bindings = new List<UiBinding>();
        Resolve(element, style, bindings);
        foreach (var fields in (object?[][])[style.Base, style.Hover, style.Pressed]) Aero(fields);
        if (bindings.Count > MaxBindings) throw new DecorationException($"a node has at most {MaxBindings} bindings");
        var tracks = Triggers
            .Where(t => t.Of(element) is not null)
            .SelectMany(t => t.Of(element)!(new Transforms()).Tracks(t.Trigger))
            .ToList();
        if (tracks.Count > MaxTracks) throw new DecorationException($"a node has at most {MaxTracks} tracks");
        var role = element.Role;
        if (element.Clicked is not null)
        {
            if (role is not (null or UiRole.Custom)) throw new DecorationException($"a node the policy hears the clicks of is Custom, not {role}");
            role = UiRole.Custom;
        }
        var shape = new NodeShape(
            role,
            element.Edges,
            element.EdgeBand,
            content,
            tracks.Count == 0 ? null : new UiMotion([.. tracks]),
            element.Animation,
            [.. element.Animations.OrderBy(a => a.Key).Select(a => new UiPropertyAnimation(a.Key, a.Value))],
            [.. bindings.OrderBy(b => b.Target)],
            StyleFields.Style(style.Hover),
            StyleFields.Style(style.Pressed));
        return new BuiltNode(segment, shape, style.Base, children, element.Clicked);
    }

    /// <summary>A node's style unhovered, and its hover and pressed overrides.</summary>
    sealed class Styles
    {
        public object?[] Base { get; } = StyleFields.Empty();

        public object?[] Hover { get; } = StyleFields.Empty();

        public object?[] Pressed { get; } = StyleFields.Empty();

        /// <summary>
        /// <paramref name="field"/> as <paramref name="at"/> says in each state: what it reads of
        /// the node's hover and press goes into that override, whatever its value (so that the
        /// overrides of one node are the same in every combination).
        /// </summary>
        public void Set(StyleField field, Func<NodeState, object?> at)
        {
            NodeState plain = new(false, false), hovered = new(true, false), pressed = new(true, true);
            Base[(int)field] = at(plain);
            var hover = at(hovered);
            var press = at(pressed);
            bool readsHover = plain.ReadHovered || hovered.ReadHovered || pressed.ReadHovered;
            bool readsPress = plain.ReadPressed || hovered.ReadPressed || pressed.ReadPressed;
            if (readsHover) Hover[(int)field] = hover;
            if (readsPress) Pressed[(int)field] = press;
        }

        public void Plain(StyleField field, object? value) => Base[(int)field] = value;
    }

    static void Resolve(Element e, Styles style, List<UiBinding> bindings)
    {
        e.Layout(style.Base);
        style.Plain(StyleField.Margin, e.Margin);
        style.Plain(StyleField.Width, Length(e.Width, e.RelativeWidth));
        style.Plain(StyleField.Height, Length(e.Height, e.RelativeHeight));
        style.Plain(StyleField.MinWidth, Length(e.MinWidth, null));
        style.Plain(StyleField.MinHeight, Length(e.MinHeight, null));
        style.Plain(StyleField.MaxWidth, Length(e.MaxWidth, null));
        style.Plain(StyleField.MaxHeight, Length(e.MaxHeight, null));
        style.Plain(StyleField.Grow, e.Grow);
        style.Plain(StyleField.Shrink, e.Shrink);
        style.Plain(StyleField.FontFamily, e.Font);
        style.Plain(StyleField.FontWeight, e.FontWeight);
        style.Plain(StyleField.TextAlign, e.TextAlign);
        style.Plain(StyleField.Overflow, e.Overflow);
        style.Plain(StyleField.Origin, e.Origin);
        style.Plain(StyleField.Blend, e.Blend);
        Look(style, StyleField.BorderWidth, e.BorderWidth, null, bindings);
        Look(style, StyleField.BorderColor, e.BorderColour, null, bindings);
        Look(style, StyleField.CornerRadius, e.CornerRadius, null, bindings);
        Look(style, StyleField.Opacity, e.Opacity, UiBindTarget.Opacity, bindings);
        Look(style, StyleField.Color, e.Colour, null, bindings);
        Look(style, StyleField.FontSize, e.FontSize, null, bindings);
        Look(style, StyleField.Rotation, e.Rotation, UiBindTarget.Rotation, bindings);
        Look(style, StyleField.Backdrop, e.Backdrop, null, bindings);
        Look(style, StyleField.Shadows, e.Shadows, null, bindings);
        Look(style, StyleField.TextShadows, e.TextShadows, null, bindings);
        Bind(e.Scale, UiBindTarget.Scale, bindings);
        Bind(e.ScaleX, UiBindTarget.ScaleX, bindings);
        Bind(e.ScaleY, UiBindTarget.ScaleY, bindings);
        var both = e.Scale is { Bound: null } scale ? scale : null;
        var wide = e.ScaleX is { Bound: null } sx ? sx : null;
        var tall = e.ScaleY is { Bound: null } sy ? sy : null;
        if (both is not null || wide is not null || tall is not null)
        {
            style.Set(StyleField.Scale, n =>
            {
                float s = both?.At(n) ?? 1;
                return new UiVec2(wide?.At(n) ?? s, tall?.At(n) ?? s);
            });
        }
        Bind(e.OffsetX, UiBindTarget.OffsetX, bindings);
        Bind(e.OffsetY, UiBindTarget.OffsetY, bindings);
        var x = e.OffsetX is { Bound: null } ox ? ox : null;
        var y = e.OffsetY is { Bound: null } oy ? oy : null;
        if (x is not null || y is not null)
            style.Set(StyleField.Offset, n => new UiVec2(x?.At(n) ?? 0, y?.At(n) ?? 0));
        Bind(e.Fill, null, bindings);
        Bind(e.Background, null, bindings);
        if (e.Fill is not null || e.Background is not null)
        {
            var fill = e.Fill;
            var background = e.Background;
            style.Set(StyleField.Fill, n => fill?.At(n) ?? (background is null ? null : new UiFill.Solid(background.At(n))));
        }
        Mix(e.MixBackground, UiBindTarget.FillMix, bindings);
        Mix(e.MixColour, UiBindTarget.ColorMix, bindings);
        Mix(e.MixShadows, UiBindTarget.ShadowMix, bindings);
        Mix(e.MixTextShadows, UiBindTarget.TextShadowMix, bindings);
    }

    // The shadows, the text shadows and the gradient's stops of a style (or an override): their
    // counts, and the stops in order (their offsets clamped into 0 to 1, as kokeWM does).
    static void Aero(object?[] fields)
    {
        if (fields[(int)StyleField.Shadows] is UiList<UiShadow> { Count: > MaxShadows } shadows)
            throw new DecorationException($"a node has at most {MaxShadows} shadows, not {shadows.Count}");
        if (fields[(int)StyleField.TextShadows] is UiList<UiTextShadow> { Count: > MaxTextShadows } texts)
            throw new DecorationException($"a node has at most {MaxTextShadows} text shadows, not {texts.Count}");
        if (fields[(int)StyleField.Fill] is not UiFill.Gradient { Stops: var stops }) return;
        if (stops.Count is < Gradient.MinStops or > Gradient.MaxStops)
            throw new DecorationException($"a gradient has {Gradient.MinStops} to {Gradient.MaxStops} stops, not {stops.Count}");
        float last = 0;
        foreach (var stop in stops)
        {
            if (float.IsNaN(stop.Offset)) throw new DecorationException("a gradient's stop is at no offset (NaN)");
            float at = Math.Clamp(stop.Offset, 0, 1);
            if (at < last) throw new DecorationException("a gradient's stops go from 0 to 1 in order");
            last = at;
        }
    }

    static UiLength? Length(float? px, float? fraction) =>
        fraction is { } f ? new UiLength.Fraction(f) : px is { } p ? new UiLength.Px(p) : null;

    // A property of the node's look: its values and overrides, or its binding.
    static void Look<T>(Styles style, StyleField field, Prop<T>? prop, UiBindTarget? target, List<UiBinding> bindings)
    {
        if (prop is null) return;
        if (prop.Bound is not null)
        {
            Bind(prop, target, bindings);
            return;
        }
        style.Set(field, n => prop.At(n));
    }

    static void Bind<T>(Prop<T>? prop, UiBindTarget? target, List<UiBinding> bindings)
    {
        if (prop?.Bound is not { } bound) return;
        if (target is not { } driven)
            throw new DecorationException("an interaction drives only a drawn number: the opacity, the rotation, the scale or the offset (a color mixes: MixBackground)");
        bindings.Add(bound.Binding(driven));
    }

    static void Mix(InteractionMix? mix, UiBindTarget target, List<UiBinding> bindings)
    {
        if (mix is null) return;
        bindings.Add(mix.Value.Binding(target) with { MixTo = mix.To });
    }
}
