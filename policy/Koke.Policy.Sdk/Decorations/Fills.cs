// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>Gradients, as decorations write them (<see cref="Element.Fill"/>): 2 to 8 colors that go into each other.</summary>
public static class Gradient
{
    /// <summary>Along a line <paramref name="degrees"/> clockwise from the top (180: to the bottom), through <paramref name="colours"/> evenly spaced.</summary>
    /// <exception cref="ArgumentException">Not 2 to 8 colors.</exception>
    public static UiFill.Gradient Linear(float degrees, params ReadOnlySpan<UiColor> colours) =>
        Of(new UiGradientShape.Linear(degrees), Spaced(colours));

    /// <summary>Along a line <paramref name="degrees"/> clockwise from the top, through <paramref name="stops"/> (offsets 0 to 1, ascending).</summary>
    /// <exception cref="ArgumentException">Not 2 to 8 stops.</exception>
    public static UiFill.Gradient Linear(float degrees, params ReadOnlySpan<(float Offset, UiColor Colour)> stops) =>
        Of(new UiGradientShape.Linear(degrees), Stops(stops));

    /// <summary>Out from the middle as far as <paramref name="radius"/> of the box's longer side (0 to 4), through <paramref name="colours"/> evenly spaced.</summary>
    /// <exception cref="ArgumentException">Not 2 to 8 colors.</exception>
    public static UiFill.Gradient Radial(float radius, params ReadOnlySpan<UiColor> colours) =>
        Of(new UiGradientShape.Radial(radius), Spaced(colours));

    /// <summary>Out from the middle as far as <paramref name="radius"/> of the box's longer side, through <paramref name="stops"/>.</summary>
    /// <exception cref="ArgumentException">Not 2 to 8 stops.</exception>
    public static UiFill.Gradient Radial(float radius, params ReadOnlySpan<(float Offset, UiColor Colour)> stops) =>
        Of(new UiGradientShape.Radial(radius), Stops(stops));

    internal const int MinStops = 2, MaxStops = 8;

    static UiStop[] Spaced(ReadOnlySpan<UiColor> colours)
    {
        var stops = new UiStop[colours.Length];
        for (int i = 0; i < colours.Length; i++) stops[i] = new UiStop(colours.Length == 1 ? 0 : (float)i / (colours.Length - 1), colours[i]);
        return stops;
    }

    static UiStop[] Stops(ReadOnlySpan<(float Offset, UiColor Colour)> stops)
    {
        var made = new UiStop[stops.Length];
        for (int i = 0; i < stops.Length; i++) made[i] = new UiStop(stops[i].Offset, stops[i].Colour);
        return made;
    }

    static UiFill.Gradient Of(UiGradientShape shape, UiStop[] stops)
    {
        if (stops.Length is < MinStops or > MaxStops)
            throw new ArgumentException($"a gradient has {MinStops} to {MaxStops} stops, not {stops.Length}", nameof(stops));
        return new UiFill.Gradient(UiList.Create<UiStop>(stops)) { Shape = shape };
    }
}

/// <summary>Shadows and glows, as decorations write them (<see cref="Element.Shadows"/>).</summary>
public static class Shadow
{
    /// <summary>The shadows <paramref name="shadows"/>, back to front (at most 4).</summary>
    public static UiList<UiShadow> Of(params ReadOnlySpan<UiShadow> shadows) => UiList.Create(shadows);

    /// <summary>A shadow of <paramref name="colour"/> blurred by <paramref name="radius"/> (0 to 256), moved by <paramref name="offsetX"/> and <paramref name="offsetY"/>, larger by <paramref name="spread"/>.</summary>
    public static UiShadow Drop(UiColor colour, float radius, float offsetX = 0, float offsetY = 0, float spread = 0) =>
        new() { Color = colour, Radius = radius, OffsetX = offsetX, OffsetY = offsetY, Spread = spread };

    /// <summary>A glow: <paramref name="colour"/> added around the box, blurred by <paramref name="radius"/>, larger by <paramref name="spread"/>.</summary>
    public static UiShadow Glow(UiColor colour, float radius, float spread = 0) =>
        new() { Color = colour, Radius = radius, Spread = spread, Blend = UiBlend.Add };
}

/// <summary>
/// Shadows, glows and outlines of text, as decorations write them (<see cref="Element.TextShadows"/>;
/// stage 5). A radius reads as a box shadow's: the blur reaches as far as it, which looks thinner
/// than CSS text-shadow's blur of the same number (about 1.5 times CSS's looks the same).
/// </summary>
public static class TextShadow
{
    /// <summary>The text shadows <paramref name="shadows"/>, back to front (at most 4); none stops the parent's.</summary>
    public static UiList<UiTextShadow> Of(params ReadOnlySpan<UiTextShadow> shadows) => UiList.Create(shadows);

    /// <summary>A shadow of <paramref name="colour"/> blurred by <paramref name="radius"/> (0 to 64), moved by <paramref name="offsetX"/> and <paramref name="offsetY"/> (-64 to 64), its glyphs grown by <paramref name="spread"/> (0 to 16) first.</summary>
    public static UiTextShadow Drop(UiColor colour, float radius, float offsetX = 0, float offsetY = 0, float spread = 0) =>
        new() { Color = colour, Radius = radius, OffsetX = offsetX, OffsetY = offsetY, Spread = spread };

    /// <summary>A glow: <paramref name="colour"/> added around the text, blurred by <paramref name="radius"/>, its glyphs grown by <paramref name="spread"/> first.</summary>
    public static UiTextShadow Glow(UiColor colour, float radius, float spread = 0) =>
        new() { Color = colour, Radius = radius, Spread = spread, Blend = UiBlend.Add };

    /// <summary>An outline of <paramref name="colour"/> around the glyphs, <paramref name="width"/> wide (0 to 16), unblurred.</summary>
    public static UiTextShadow Outline(UiColor colour, float width) => new() { Color = colour, Spread = width };
}
