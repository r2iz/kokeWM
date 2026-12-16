// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// A node's style (stage 3; m6-plan 4.3a): every property is optional, null is unspecified. An
/// override (<see cref="UiNode.Hover"/>, <see cref="UiNode.Pressed"/>, a case) sets only the
/// properties it has. kokeWM clamps a number outside its range into it; one that is not finite
/// refuses the declaration. Lengths are logical pixels.
/// </summary>
public sealed record UiStyle
{
    /// <summary>How the children are laid out (layout is never inherited; it moves by FLIP only).</summary>
    public UiDirection? Direction { get; init; }

    /// <summary>Where the children go across the direction.</summary>
    public UiAlign? AlignItems { get; init; }

    /// <summary>Where the children go along the direction.</summary>
    public UiJustify? JustifyContent { get; init; }

    /// <summary>Between the children, 0 to 4096.</summary>
    public float? Gap { get; init; }

    /// <summary>Inside the box.</summary>
    public UiEdges? Padding { get; init; }

    /// <summary>Outside the box.</summary>
    public UiEdges? Margin { get; init; }

    /// <summary>The width.</summary>
    public UiLength? Width { get; init; }

    /// <summary>The height.</summary>
    public UiLength? Height { get; init; }

    /// <summary>The least width.</summary>
    public UiLength? MinWidth { get; init; }

    /// <summary>The least height.</summary>
    public UiLength? MinHeight { get; init; }

    /// <summary>The greatest width.</summary>
    public UiLength? MaxWidth { get; init; }

    /// <summary>The greatest height.</summary>
    public UiLength? MaxHeight { get; init; }

    /// <summary>How much of the free room it takes, 0 to 64.</summary>
    public float? Grow { get; init; }

    /// <summary>How much it gives up when room lacks, 0 to 64.</summary>
    public float? Shrink { get; init; }

    /// <summary>The border's width, 0 to 1024 (look is never inherited).</summary>
    public float? BorderWidth { get; init; }

    /// <summary>The border's color.</summary>
    public UiColor? BorderColor { get; init; }

    /// <summary>The corners' radius, 0 to 1024.</summary>
    public float? CornerRadius { get; init; }

    /// <summary>The node's and its children's opacity, 0 to 1.</summary>
    public float? Opacity { get; init; }

    /// <summary>The text's font (text is inherited from the parent's resolved style when null).</summary>
    public UiFontFamily? FontFamily { get; init; }

    /// <summary>The text's size, 4 to 256.</summary>
    public float? FontSize { get; init; }

    /// <summary>The text's weight, 100 to 900.</summary>
    public uint? FontWeight { get; init; }

    /// <summary>The color of text and icons.</summary>
    public UiColor? Color { get; init; }

    /// <summary>Where the text goes in its box.</summary>
    public UiTextAlign? TextAlign { get; init; }

    /// <summary>What becomes of text past its box.</summary>
    public UiOverflow? Overflow { get; init; }

    /// <summary>Where it is drawn, from where it is laid out, -256 to 256 each (draw-only: never layout, hits or insets).</summary>
    public UiVec2? Offset { get; init; }

    /// <summary>How much larger it is drawn, 0 to 4 each (draw-only).</summary>
    public UiVec2? Scale { get; init; }

    /// <summary>How far it is drawn turned, degrees clockwise, -3600 to 3600 (draw-only).</summary>
    public float? Rotation { get; init; }

    /// <summary>The pivot of the scale and the rotation, the tracks' too.</summary>
    public UiOrigin? Origin { get; init; }

    /// <summary>What paints the box.</summary>
    public UiFill? Fill { get; init; }

    /// <summary>The glass behind the box: what is behind it, blurred and tinted.</summary>
    public UiBackdrop? Backdrop { get; init; }

    /// <summary>Its shadows and glows, at most 4, drawn back to front; empty: none.</summary>
    public UiList<UiShadow>? Shadows { get; init; }

    /// <summary>How the node's own paint mixes with what is under it (its children do not inherit it).</summary>
    public UiBlend? Blend { get; init; }

    /// <summary>
    /// The shadows, glows and outlines of its text, at most 4, drawn back to front under a text
    /// node's text (never under an icon or an image; never layout, hits or insets). Text is
    /// inherited: null takes the parent's resolved ones (a title row's reach the labels in it),
    /// empty stops them. Stage 5: a session of a lower stage gets the style without them.
    /// </summary>
    public UiList<UiTextShadow>? TextShadows { get; init; }
}

/// <summary>A length on each side of a box.</summary>
public readonly record struct UiEdges(float Top, float Right, float Bottom, float Left);

/// <summary>A box's length.</summary>
public abstract record UiLength
{
    private protected UiLength()
    {
    }

    /// <summary>What the layout gives it.</summary>
    public sealed record Auto : UiLength;

    /// <summary><paramref name="Value"/> logical pixels.</summary>
    public sealed record Px(float Value) : UiLength;

    /// <summary><paramref name="Value"/> of the parent's box, 0 to 1.</summary>
    public sealed record Fraction(float Value) : UiLength;
}

/// <summary>A text's font.</summary>
public abstract record UiFontFamily
{
    private protected UiFontFamily()
    {
    }

    /// <summary>The system's font of a kind.</summary>
    public sealed record Generic(UiGenericFamily Family) : UiFontFamily;

    /// <summary>The family of this name (at most 64 bytes).</summary>
    public sealed record Named(string Name) : UiFontFamily;
}

/// <summary>How a box lays out its children.</summary>
public enum UiDirection
{
    /// <summary>Side by side.</summary>
    Row = 1,
    /// <summary>One under another.</summary>
    Column = 2,
}

/// <summary>Where children go across the direction.</summary>
public enum UiAlign
{
    /// <summary>At the start.</summary>
    Start = 1,
    /// <summary>In the middle.</summary>
    Center = 2,
    /// <summary>At the end.</summary>
    End = 3,
    /// <summary>Across the whole box.</summary>
    Stretch = 4,
}

/// <summary>Where children go along the direction.</summary>
public enum UiJustify
{
    /// <summary>At the start.</summary>
    Start = 1,
    /// <summary>In the middle.</summary>
    Center = 2,
    /// <summary>At the end.</summary>
    End = 3,
    /// <summary>The room between them, none at the ends.</summary>
    SpaceBetween = 4,
    /// <summary>The room around each, half at the ends.</summary>
    SpaceAround = 5,
    /// <summary>The same room between them and at the ends.</summary>
    SpaceEvenly = 6,
}

/// <summary>A kind of the system's fonts.</summary>
public enum UiGenericFamily
{
    /// <summary>Sans serif.</summary>
    SansSerif = 1,
    /// <summary>Serif.</summary>
    Serif = 2,
    /// <summary>Monospace.</summary>
    Monospace = 3,
}

/// <summary>Where a text goes in its box.</summary>
public enum UiTextAlign
{
    /// <summary>At the start.</summary>
    Start = 1,
    /// <summary>In the middle.</summary>
    Center = 2,
    /// <summary>At the end.</summary>
    End = 3,
}

/// <summary>What becomes of a text past its box.</summary>
public enum UiOverflow
{
    /// <summary>It is cut.</summary>
    Clip = 1,
    /// <summary>It ends in an ellipsis.</summary>
    Ellipsis = 2,
}

/// <summary>A pair of numbers: an offset in logical pixels, or a scale.</summary>
public readonly record struct UiVec2(float X, float Y);

/// <summary>A point of a node's box, as fractions of it, 0 to 1 each.</summary>
public readonly record struct UiOrigin(float X, float Y);

/// <summary>What paints a box.</summary>
public abstract record UiFill
{
    private protected UiFill()
    {
    }

    /// <summary>One color.</summary>
    public sealed record Solid(UiColor Color) : UiFill;

    /// <summary>Colors that go into each other, at 2 to 8 <paramref name="Stops"/> whose offsets ascend in 0 to 1.</summary>
    public sealed record Gradient(UiList<UiStop> Stops) : UiFill
    {
        /// <summary>Its shape; null: linear, to the bottom.</summary>
        public UiGradientShape? Shape { get; init; }
    }

    /// <summary>An image kokeWM holds, by its key.</summary>
    public sealed record Image(UiImageKey Key) : UiFill
    {
        /// <summary>What it is pinned to; null: the node.</summary>
        public UiAnchor? Anchor { get; init; }

        /// <summary>How it fills the box; null: stretched.</summary>
        public UiFit? Fit { get; init; }

        /// <summary>Its opacity, 0 to 1; null: 1.</summary>
        public float? Opacity { get; init; }
    }

    /// <summary>
    /// Drawn by the policy's shader of <paramref name="Key"/> (stage 4; kind
    /// <see cref="Shaders.ShaderKind.UiFill"/>: <see cref="Shaders.Shader.Fill"/>), which kokeWM
    /// composites as an image of the node's size (its shape, corners, clip and opacity). A fill made
    /// with <see cref="Shaders.Shader.Fill"/> in a decoration's <c>Build</c> has its shader sent by
    /// the SDK; one made from a key alone needs it declared (<see cref="PolicyBuilder.Shaders"/>).
    /// Before stage 4 the host leaves the fill out.
    /// </summary>
    public sealed record Shader(Shaders.ShaderKey Key) : UiFill
    {
        /// <summary>Its user values (<c>p[4]</c>), at most 16.</summary>
        public UiList<float> Params { get; init; } = [];

        /// <summary>Drawn every frame while the node shows; false: drawn again only when its inputs change.</summary>
        public bool Animated { get; init; }
    }
}

/// <summary>A gradient's shape.</summary>
public abstract record UiGradientShape
{
    private protected UiGradientShape()
    {
    }

    /// <summary>Along a line <paramref name="Degrees"/> clockwise from the top (180: to the bottom).</summary>
    public sealed record Linear(float Degrees) : UiGradientShape;

    /// <summary>Out from a center, as far as <paramref name="Radius"/> of the box's longer side (0 to 4).</summary>
    public sealed record Radial(float Radius) : UiGradientShape
    {
        /// <summary>Its center; null: the middle.</summary>
        public UiOrigin? Center { get; init; }
    }
}

/// <summary>A gradient's color at <paramref name="Offset"/> (0 to 1) along it.</summary>
public readonly record struct UiStop(float Offset, UiColor Color);

/// <summary>What an image fill is pinned to.</summary>
public enum UiAnchor
{
    /// <summary>The node's box.</summary>
    Node = 1,
    /// <summary>The window.</summary>
    Window = 2,
    /// <summary>The output.</summary>
    Screen = 3,
}

/// <summary>How an image fills a box.</summary>
public enum UiFit
{
    /// <summary>Stretched over it.</summary>
    Stretch = 1,
    /// <summary>Repeated over it.</summary>
    Tile = 2,
    /// <summary>Scaled to cover it, cut at the sides.</summary>
    Cover = 3,
}

/// <summary>The glass behind a box: what is behind it, blurred, and tinted over.</summary>
/// <remarks>An output blurs at most twice its pixels of glass a frame, each glass counted with
/// the blur's reach; the frontmost windows' glasses are taken first, and those past it draw
/// the blur they kept, refreshed in turn (their tint alone until they have one, or once it has
/// been out of date for a quarter second).</remarks>
public sealed record UiBackdrop
{
    /// <summary>How far it blurs, logical pixels, 0 to 64; 0: the tint alone.</summary>
    public float BlurRadius { get; init; }

    /// <summary>The saturation of what it blurs, 0 to 2; null: 1.</summary>
    public float? Saturation { get; init; }

    /// <summary>Over the blurred scene; alone when kokeWM's budget drops the blur.</summary>
    public UiColor Tint { get; init; }

    /// <summary>Whether the glass goes under the window too (the root's only); null: true.</summary>
    public bool? UnderClient { get; init; }
}

/// <summary>A shadow, or with no offset, a color and an adding blend, a glow.</summary>
public sealed record UiShadow
{
    /// <summary>Its color.</summary>
    public UiColor Color { get; init; }

    /// <summary>How far it blurs, 0 to 256.</summary>
    public float Radius { get; init; }

    /// <summary>How far right it goes, -256 to 256.</summary>
    public float OffsetX { get; init; }

    /// <summary>How far down it goes, -256 to 256.</summary>
    public float OffsetY { get; init; }

    /// <summary>How much larger than the box it is, 0 to 256.</summary>
    public float Spread { get; init; }

    /// <summary>How it mixes with what is under it; null: normally.</summary>
    public UiBlend? Blend { get; init; }
}

/// <summary>
/// A shadow, a glow or an outline of a text's glyphs (stage 5): their coverage grown by
/// <see cref="Spread"/>, then blurred by <see cref="Radius"/>. Its radius reads as a box
/// shadow's: the blur reaches as far as it (three standard deviations), so it looks thinner than
/// CSS text-shadow's blur of the same number (two); about 1.5 times CSS's looks the same.
/// </summary>
public sealed record UiTextShadow
{
    /// <summary>Its color (the text color's alpha is not applied to it; the node's opacity is).</summary>
    public UiColor Color { get; init; }

    /// <summary>How far its blur reaches, 0 to 64; 0: a hard edge.</summary>
    public float Radius { get; init; }

    /// <summary>How far right it goes, -64 to 64.</summary>
    public float OffsetX { get; init; }

    /// <summary>How far down it goes, -64 to 64.</summary>
    public float OffsetY { get; init; }

    /// <summary>How far the glyphs' outline grows before the blur, 0 to 16 (with radius 0, an outline this wide).</summary>
    public float Spread { get; init; }

    /// <summary>How it mixes with what is under it; null: normally.</summary>
    public UiBlend? Blend { get; init; }
}

/// <summary>How paint mixes with what is under it.</summary>
public enum UiBlend
{
    /// <summary>Over it.</summary>
    Normal = 1,
    /// <summary>Added to it.</summary>
    Add = 2,
    /// <summary>Screened over it.</summary>
    Screen = 3,
    /// <summary>Multiplied with it.</summary>
    Multiply = 4,
}
