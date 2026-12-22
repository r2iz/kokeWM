// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Consent;

/// <summary>What the cards and the badge are made of.</summary>
internal static class Controls
{
    /// <summary>A figure's cell in a caption, and a colon's.</summary>
    private const float Figure = 7.5f, Colon = 4;

    /// <summary>The width of a grant's <see cref="Clock"/>.</summary>
    public const float ClockWidth = (3 * Figure) + Colon;

    public static Part Column(float gap, params UiList<Part> children) =>
        new Box(children) { Style = new() { Direction = UiDirection.Column, Gap = gap } };

    public static Part Row(float gap, params UiList<Part> children) =>
        new Box(children) { Style = new() { Direction = UiDirection.Row, Gap = gap, AlignItems = UiAlign.Center } };

    /// <summary><paramref name="start"/> at one end and <paramref name="end"/> at the other.</summary>
    public static Part Spread(Part start, Part end) => new Box(start, end)
    {
        Style = new() { Direction = UiDirection.Row, Gap = 0, AlignItems = UiAlign.Center, JustifyContent = UiJustify.SpaceBetween },
    };

    /// <summary>An opaque card with a shadow, as high as <paramref name="content"/> if not <paramref name="height"/>.</summary>
    public static Part Card(Extent width, UiEdges padding, float radius, Tone edge, Part content, float? height = null) => new Box(content)
    {
        Card = true,
        Width = width,
        Height = height,
        Fill = Theme.Surface,
        Edge = edge,
        Style = new()
        {
            Direction = UiDirection.Column,
            Gap = 0,
            JustifyContent = UiJustify.Center,
            Padding = padding,
            CornerRadius = radius,
            BorderWidth = 1,
            Shadows =
            [
                new() { Color = new(0x00000066), Radius = 44, OffsetY = 16 },
                new() { Color = new(0x0000004D), Radius = 9, OffsetY = 2 },
            ],
        },
    };

    /// <summary>A tinted box in a card.</summary>
    public static Part Inset(Tone fill, Tone edge, UiEdges padding, Part content) => new Box(content)
    {
        Fill = fill,
        Edge = edge,
        Style = new() { Direction = UiDirection.Column, Gap = 0, Padding = padding, CornerRadius = 14, BorderWidth = 1 },
    };

    public static UiEdges Sides(float vertical, float horizontal) => new(vertical, horizontal, vertical, horizontal);

    /// <summary>A glyph on a tile of its color.</summary>
    public static Part Tile(Glyph glyph, float side, Tone color) => new Box(new Picture(glyph, MathF.Round(side * 0.58f), color))
    {
        Width = Extent.Of(side),
        Height = side,
        Fill = Theme.Mix(Theme.Surface, color, 0.17f),
        Style = Middle((float)(side * 0.28)),
    };

    /// <summary>The tile of a kind of access, in its accent.</summary>
    public static Part AccessTile(float side) => new Choose(
        new Case(!Given.Controls, Tile(Glyph.Eye, side, Theme.Accent)),
        new Case(Given.Desktop, Tile(Glyph.Display, side, Theme.Accent)),
        new Case(When.Always, Tile(Glyph.Pointer, side, Theme.Accent)));

    /// <summary>
    /// An agent that has a name: its number, looking as it does beside its pointer, and then the
    /// name in what the surface's width without <paramref name="less"/> leaves.
    /// </summary>
    public static Part Agent(Type type, float less)
    {
        const float gap = 8;
        return new Box(Number, Name(type, less + NumberWidth + gap))
        {
            Style = new() { Direction = UiDirection.Row, Gap = gap, AlignItems = UiAlign.Center, Padding = Sides(3, 0) },
        };
    }

    public const float NumberWidth = 44;

    /// <summary>Past five figures a number reaches out of the box: it is never cut.</summary>
    public static Part Number => new Box(
        new Label(Words.Number, Type.Caption, Extent.Of(NumberWidth)) { Ink = Theme.Text, Align = UiTextAlign.Center, Room = 72 })
    {
        Width = Extent.Of(NumberWidth),
        Height = 20,
        Fill = Theme.Well,
        Edge = Theme.Accent,
        Style = Middle(7.5f) with { BorderWidth = 1 },
    };

    /// <summary>The agent's own word for itself: cut before anything else is.</summary>
    public static Part Name(Type type, float less) =>
        new Label(new Say.Of(Data.AgentName), type, Extent.FullLess(less)) { Ink = Theme.Text, Fit = Fit.Ellipsis };

    public static Part Dot(Tone color) => new Box
    {
        Width = Extent.Of(8),
        Height = 8,
        Fill = color,
        Style = new() { Direction = UiDirection.Row, Gap = 0, CornerRadius = 4 },
    };

    /// <summary>The seconds left to decide, between two texts.</summary>
    public static Part Seconds() => new Box(
        new Label(Words.BeforeSeconds, Type.Caption, Extent.Of(28)) { Ink = Theme.Text, Align = UiTextAlign.End },
        Row(0, new Figures(Clock.Seconds, Figure, Colon, Theme.Text)),
        new Choose(
            new Case(Given.Japanese, AfterSeconds(12)),
            new Case(When.Always, AfterSeconds(26))))
    {
        Layer = true,
        Style = new() { Direction = UiDirection.Row, Gap = 3, AlignItems = UiAlign.Center },
    };

    /// <summary>Its slot ends where the bar does. A wider font reaches into the card's padding, never over the figures.</summary>
    private static Part AfterSeconds(float width) => new Label(Words.AfterSeconds, Type.Caption, Extent.Of(width))
    {
        Ink = Theme.Text,
        Room = width + 22,
    };

    /// <summary>The minutes and seconds left of a grant.</summary>
    public static Part Minutes() => new Box(new Figures(Clock.Minutes, Figure, Colon, Theme.Quiet))
    {
        Layer = true,
        Width = Extent.Of(ClockWidth),
        Style = new() { Direction = UiDirection.Row, Gap = 0, AlignItems = UiAlign.Center },
    };

    /// <summary>The button that does what a card is about.</summary>
    public static Part Main(Act act, Say text, Extent width, float height) => Button(act, text, width, height, Theme.Accent, Theme.Ink);

    public static Part Plain(Act act, Say text, Extent width, float height) => Button(act, text, width, height, Theme.Raised, Theme.Text);

    private static Part Button(Act act, Say text, Extent width, float height, Tone fill, Tone ink)
    {
        return new Button(act, text, width, height)
        {
            CornerRadius = height > 36 ? 12 : 9,
            Rest = Filled(fill, ink),
            Hover = Filled(Theme.Mix(fill, Theme.White, 0.16f), ink),
            Pressed = Filled(Theme.Mix(fill, Theme.Black, 0.22f), ink),
            Asleep = Filled(Theme.Mix(Theme.Surface, fill, 0.3f), Theme.Quiet),
        };

        static Look Filled(Tone fill, Tone ink) => new(fill, Theme.Mix(fill, Theme.White, 0.12f), ink);
    }

    private static UiStyle Middle(float radius) => new()
    {
        Direction = UiDirection.Row,
        Gap = 0,
        AlignItems = UiAlign.Center,
        JustifyContent = UiJustify.Center,
        CornerRadius = radius,
    };
}
