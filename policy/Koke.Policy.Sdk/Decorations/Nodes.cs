// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

// The tree a decoration's Build returns (ADR-031 decision 46): osu!framework-like nodes, their
// properties set by object initializers, a container's children by a collection expression,
// reusable parts as Components. The SDK compiles a tree into the declaration kokeWM draws
// (UiDecoration); nothing here is sent as it is.

/// <summary>A node of a decoration's tree: an <see cref="Element"/>, or a <see cref="Component"/> that builds one.</summary>
public abstract class Node
{
    private protected Node()
    {
    }

    /// <summary>
    /// What tells it apart from its siblings across builds (null: its type and place among its
    /// siblings of that type): its id kokeWM knows it by, and what keeps its animation going
    /// through a rebuild or a hot reload, comes from the keys on its way to the root.
    /// </summary>
    public string? Key { get; init; }
}

/// <summary>
/// A part of a tree that builds itself from the window's state, with what its constructor takes
/// (SwiftUI's view, React's component): its <see cref="Build"/> is pure, the same tree for the same
/// state.
/// </summary>
public abstract class Component : Node
{
    /// <summary>The part, for <paramref name="state"/>.</summary>
    protected abstract Node Build(DecorationState state);

    internal Node BuildFor(DecorationState state) => Build(state);

    /// <summary>A property as <paramref name="look"/> says in the node's state (<see cref="Prop.Look{T}"/>).</summary>
    protected static Prop<T> Look<T>(Func<NodeState, T> look) => Prop.Look(look);
}

/// <summary>A click on a node the policy hears (<see cref="Element.Clicked"/>): the window and the button (<c>BTN_LEFT</c>, <c>BTN_RIGHT</c> or <c>BTN_MIDDLE</c>).</summary>
public sealed record UiClick(WindowId Window, uint Button);

/// <summary>
/// A node kokeWM draws: its role, its style (each property optional: unset is the contract's
/// default, or the parent's for text), how it animates, what drives it, and its transforms.
/// </summary>
public abstract class Element : Node
{
    private protected Element()
    {
    }

    /// <summary>What kokeWM does with it (null: nothing, or <see cref="UiRole.Custom"/> with <see cref="Clicked"/>).</summary>
    public UiRole? Role { get; init; }

    /// <summary>The edges a <see cref="UiRole.ResizeEdge"/> resizes; null: every edge.</summary>
    public ResizeEdges? Edges { get; init; }

    /// <summary>The band a <see cref="UiRole.ResizeEdge"/> takes, logical pixels, 0 to 32; null: 4.</summary>
    public uint? EdgeBand { get; init; }

    /// <summary>What the policy does on a click on it (its role is <see cref="UiRole.Custom"/>).</summary>
    public Action<Changes, UiClick>? Clicked { get; init; }

    /// <summary>How much of the free room it takes, 0 to 64.</summary>
    public float? Grow { get; init; }

    /// <summary>How much it gives up when room lacks, 0 to 64.</summary>
    public float? Shrink { get; init; }

    /// <summary>Its width in logical pixels; null: what the layout gives it.</summary>
    public float? Width { get; init; }

    /// <summary>Its height in logical pixels; null: what the layout gives it.</summary>
    public float? Height { get; init; }

    /// <summary>Its width as a part of its parent's, 0 to 1 (over <see cref="Width"/>).</summary>
    public float? RelativeWidth { get; init; }

    /// <summary>Its height as a part of its parent's, 0 to 1 (over <see cref="Height"/>).</summary>
    public float? RelativeHeight { get; init; }

    /// <summary>Its least width in logical pixels.</summary>
    public float? MinWidth { get; init; }

    /// <summary>Its least height in logical pixels.</summary>
    public float? MinHeight { get; init; }

    /// <summary>Its greatest width in logical pixels.</summary>
    public float? MaxWidth { get; init; }

    /// <summary>Its greatest height in logical pixels.</summary>
    public float? MaxHeight { get; init; }

    /// <summary>Outside its box.</summary>
    public UiEdges? Margin { get; init; }

    /// <summary>What paints its box: one color.</summary>
    public Prop<UiColor>? Background { get; init; }

    /// <summary>What paints its box: a gradient or an image (<see cref="UiImage.Fill"/>), over <see cref="Background"/>.</summary>
    public Prop<UiFill>? Fill { get; init; }

    /// <summary>Its border's width, 0 to 1024.</summary>
    public Prop<float>? BorderWidth { get; init; }

    /// <summary>Its border's color.</summary>
    public Prop<UiColor>? BorderColour { get; init; }

    /// <summary>Its corners' radius, 0 to 1024.</summary>
    public Prop<float>? CornerRadius { get; init; }

    /// <summary>Its and its children's opacity, 0 to 1.</summary>
    public Prop<float>? Opacity { get; init; }

    /// <summary>The color of its text and icons (its children's too, unless they set theirs).</summary>
    public Prop<UiColor>? Colour { get; init; }

    /// <summary>Its text's font (its children's too).</summary>
    public UiFontFamily? Font { get; init; }

    /// <summary>Its text's size, 4 to 256 (its children's too).</summary>
    public Prop<float>? FontSize { get; init; }

    /// <summary>Its text's weight, 100 to 900 (its children's too).</summary>
    public uint? FontWeight { get; init; }

    /// <summary>Where its text goes in its box (its children's too).</summary>
    public UiTextAlign? TextAlign { get; init; }

    /// <summary>What becomes of its text past its box (its children's too).</summary>
    public UiOverflow? Overflow { get; init; }

    /// <summary>How far right it is drawn from where it is laid out, -256 to 256 (drawn only).</summary>
    public Prop<float>? OffsetX { get; init; }

    /// <summary>How far down it is drawn from where it is laid out, -256 to 256 (drawn only).</summary>
    public Prop<float>? OffsetY { get; init; }

    /// <summary>How much larger it is drawn, 0 to 4 (drawn only).</summary>
    public Prop<float>? Scale { get; init; }

    /// <summary>How much wider it is drawn, 0 to 4, over <see cref="Scale"/> (drawn only).</summary>
    public Prop<float>? ScaleX { get; init; }

    /// <summary>How much taller it is drawn, 0 to 4, over <see cref="Scale"/> (drawn only).</summary>
    public Prop<float>? ScaleY { get; init; }

    /// <summary>How far it is drawn turned, degrees clockwise (drawn only).</summary>
    public Prop<float>? Rotation { get; init; }

    /// <summary>The pivot of its scale and rotation, as parts of its box.</summary>
    public UiOrigin? Origin { get; init; }

    /// <summary>The glass behind it.</summary>
    public Prop<UiBackdrop>? Backdrop { get; init; }

    /// <summary>Its shadows and glows, at most 4, back to front.</summary>
    public Prop<UiList<UiShadow>>? Shadows { get; init; }

    /// <summary>How its own paint mixes with what is under it.</summary>
    public UiBlend? Blend { get; init; }

    /// <summary>
    /// Its text's shadows, glows and outlines (<see cref="TextShadow"/>), at most 4, back to
    /// front: its children's text's too, unless they set theirs (an empty list stops them).
    /// Drawn under text only, never under icons or images, and never layout. Stage 5: a kokeWM
    /// of a lower stage draws the decoration without them.
    /// </summary>
    public Prop<UiList<UiTextShadow>>? TextShadows { get; init; }

    /// <summary>Its fill mixed toward a color as an interaction goes (<see cref="InteractionValue.Mix"/>).</summary>
    public InteractionMix? MixBackground { get; init; }

    /// <summary>Its text and icons' color mixed toward a color as an interaction goes.</summary>
    public InteractionMix? MixColour { get; init; }

    /// <summary>Its shadows' colors mixed toward a color as an interaction goes.</summary>
    public InteractionMix? MixShadows { get; init; }

    /// <summary>Its text shadows' colors mixed toward a color as an interaction goes.</summary>
    public InteractionMix? MixTextShadows { get; init; }

    /// <summary>How its and its subtree's properties change; null: as its parent's (none at the root: at once).</summary>
    public UiAnimation? Animation { get; init; }

    /// <summary>How each property changes, over <see cref="Animation"/>: <c>Animations = { [Prop.Background] = Spring.Smooth }</c>.</summary>
    public Dictionary<UiProperty, UiAnimation> Animations { get; } = new();

    /// <summary>The transforms that play when it starts to be drawn: <c>t =&gt; t.FadeTo(0).Then().FadeTo(1, 200)</c>.</summary>
    public Func<Transforms, Transforms>? OnAppear { get; init; }

    /// <summary>The transforms that play when the pointer comes onto it.</summary>
    public Func<Transforms, Transforms>? OnHover { get; init; }

    /// <summary>The transforms that play when the pointer leaves it.</summary>
    public Func<Transforms, Transforms>? OnHoverLost { get; init; }

    /// <summary>The transforms that play when a button is pressed on it.</summary>
    public Func<Transforms, Transforms>? OnPress { get; init; }

    /// <summary>The transforms that play when the button is released.</summary>
    public Func<Transforms, Transforms>? OnRelease { get; init; }

    /// <summary>The transforms that play when its window gains the focus.</summary>
    public Func<Transforms, Transforms>? OnFocus { get; init; }

    /// <summary>The transforms that play when its window loses the focus.</summary>
    public Func<Transforms, Transforms>? OnFocusLost { get; init; }

    /// <summary>The transforms that play on a click on it.</summary>
    public Func<Transforms, Transforms>? OnClick { get; init; }

    internal virtual UiContent ContentFor(Evaluation evaluation) => new UiContent.Box();

    internal virtual IReadOnlyList<Node> ChildNodes => [];

    internal virtual void Layout(object?[] style)
    {
    }
}

/// <summary>A box, the one node with children; laid out in a row by default.</summary>
public class Box : Element
{
    /// <summary>Its children, in order: <c>Children = [title, buttons]</c>.</summary>
    public IReadOnlyList<Node> Children { get; init; } = [];

    /// <summary>How its children are laid out; null: in a row.</summary>
    public UiDirection? Direction { get; init; }

    /// <summary>Where its children go across the direction.</summary>
    public UiAlign? AlignItems { get; init; }

    /// <summary>Where its children go along the direction.</summary>
    public UiJustify? JustifyContent { get; init; }

    /// <summary>Between its children, 0 to 4096.</summary>
    public float? Gap { get; init; }

    /// <summary>Inside its box.</summary>
    public UiEdges? Padding { get; init; }

    internal override IReadOnlyList<Node> ChildNodes => Children;

    internal override void Layout(object?[] style)
    {
        style[(int)StyleField.Direction] = Direction;
        style[(int)StyleField.AlignItems] = AlignItems;
        style[(int)StyleField.JustifyContent] = JustifyContent;
        style[(int)StyleField.Gap] = Gap;
        style[(int)StyleField.Padding] = Padding;
    }
}

/// <summary>A box whose children go side by side.</summary>
public class Row : Box
{
    /// <summary>A row.</summary>
    public Row()
    {
        Direction = UiDirection.Row;
    }
}

/// <summary>A box whose children go one under another.</summary>
public class Column : Box
{
    /// <summary>A column.</summary>
    public Column()
    {
        Direction = UiDirection.Column;
    }
}

/// <summary>A box whose edges resize the window (the outer box of a decoration).</summary>
public class ResizeFrame : Box
{
    /// <summary>A frame that resizes by <paramref name="edges"/> (null: every edge) in a band of <paramref name="band"/> logical pixels (0 to 32; null: kokeWM's 4).</summary>
    public ResizeFrame(uint? band = null, ResizeEdges? edges = null)
    {
        Role = UiRole.ResizeEdge;
        EdgeBand = band;
        Edges = edges;
    }
}

/// <summary>A button of a built-in glyph: a box with the role and an icon inside (its <see cref="Element.Colour"/> is the glyph's).</summary>
public class IconButton : Box
{
    /// <summary>A button that does <paramref name="role"/> (<see cref="UiRole.Custom"/>: <see cref="Element.Clicked"/>) and shows <paramref name="icon"/>.</summary>
    public IconButton(UiRole role, UiIcon icon)
    {
        Role = role;
        Children = [new Icon(icon)];
    }
}

/// <summary>A text, at most 4 KiB.</summary>
public class Text(string value) : Element
{
    /// <summary>The text.</summary>
    public string Value { get; } = value ?? throw new ArgumentNullException(nameof(value));

    internal override UiContent ContentFor(Evaluation evaluation) => new UiContent.Text(new UiText.Literal(Value));
}

/// <summary>The window's title, which kokeWM fills in (and cuts with an ellipsis): no rebuild when it changes.</summary>
public class WindowTitle : Element
{
    internal override UiContent ContentFor(Evaluation evaluation) => new UiContent.Text(new UiText.WindowTitle());
}

/// <summary>The window's app id, which kokeWM fills in.</summary>
public class WindowAppId : Element
{
    internal override UiContent ContentFor(Evaluation evaluation) => new UiContent.Text(new UiText.WindowAppId());
}

/// <summary>
/// The window's app icon, drawn by kokeWM from stage 5. Set its width and height to give it room in the layout.
/// A session below stage 5 leaves the node out.
/// </summary>
public class WindowIcon : Element
{
    /// <summary>Whether to include the icon in this tree. Use <see cref="DecorationState.HasIcon"/> to reserve room only when an icon is available.</summary>
    public bool Present { get; init; } = true;

    internal override UiContent ContentFor(Evaluation evaluation) => new UiContent.WindowAppIcon();
}

/// <summary>A built-in glyph, in its <see cref="Element.Colour"/>.</summary>
public class Icon(UiIcon glyph) : Element
{
    /// <summary>The glyph.</summary>
    public UiIcon Glyph { get; } = glyph;

    internal override UiContent ContentFor(Evaluation evaluation) => new UiContent.Icon(Glyph);
}

/// <summary>An image, which the SDK sends kokeWM with the declaration.</summary>
public class Sprite(UiImage image) : Element
{
    /// <summary>The image.</summary>
    public UiImage Image { get; } = image ?? throw new ArgumentNullException(nameof(image));

    internal override UiContent ContentFor(Evaluation evaluation)
    {
        evaluation.Uses(Image);
        return new UiContent.Image(Image.Key);
    }
}

/// <summary>Where the window goes: exactly one in a decoration's tree, in every state.</summary>
public class ClientArea : Element
{
    internal override UiContent ContentFor(Evaluation evaluation) => new UiContent.ClientArea();
}

/// <summary>
/// A decoration of the server-side-decorated windows that <see cref="Match"/> holds for (ADR-031
/// decision 46): <see cref="Build"/> returns its tree for a window's state, <see cref="Insets"/>
/// its insets. Both are pure. The SDK records what they read of the state and declares every
/// combination of it, so kokeWM switches between them without asking (decision 31).
/// </summary>
/// <example>
/// <code>
/// sealed class Plain : DecorationComponent
/// {
///     protected override Insets Insets(DecorationState s) =&gt; s.Maximized ? new(top: 28) : new(28, 3, 3, 3);
///     protected override Node Build(DecorationState s) =&gt; new ResizeFrame(band: 4)
///     {
///         Direction = UiDirection.Column,
///         Background = s.Focused ? Colour.FromHex("#222222AA") : Colour.FromHex("#333333DD"),
///         Children = [new Row { Height = 25, Role = UiRole.Title, Children = [new WindowTitle { Grow = 1 }] }, new ClientArea { Grow = 1 }],
///     };
/// }
/// </code>
/// </example>
public abstract class DecorationComponent
{
    /// <summary>The decoration of the windows <paramref name="match"/> holds for (null: every window).</summary>
    protected DecorationComponent(WindowMatch? match = null)
    {
        Match = match;
    }

    /// <summary>Which windows it decorates; null: every window.</summary>
    public WindowMatch? Match { get; }

    /// <summary>Whether it is the default package's decoration, which kokeWM keeps for when no policy runs.</summary>
    public bool DefaultPackage { get; init; }

    /// <summary>
    /// Its insets in <paramref name="state"/>, which may read the window's maximized, fullscreen and
    /// snapped edges only (they come with the configure of that state; decision 33). None by default.
    /// </summary>
    protected virtual Insets Insets(DecorationState state) => default;

    /// <summary>Its tree in <paramref name="state"/>, with exactly one <see cref="ClientArea"/>.</summary>
    protected abstract Node Build(DecorationState state);

    internal Insets InsetsFor(DecorationState state) => Insets(state);

    internal Node BuildFor(DecorationState state) => Build(state);

    /// <summary>A property as <paramref name="look"/> says in the node's state (<see cref="Prop.Look{T}"/>).</summary>
    protected static Prop<T> Look<T>(Func<NodeState, T> look) => Prop.Look(look);
}
