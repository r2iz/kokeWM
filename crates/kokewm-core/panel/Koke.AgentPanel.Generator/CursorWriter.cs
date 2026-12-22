// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Generator;

/// <summary>Writes the pointers and the frame, which stay small and have only what can be drawn.</summary>
internal static class CursorWriter
{
    /// <summary>The farthest from the hotspot, and the greatest width.</summary>
    private const double Reach = 64;
    private const double WidestDot = 4;
    private const double WidestFrame = 16;
    private const double WidestName = 256;
    private const int MostStrokes = 64;
    private const int MostRounds = 8;

    /// <summary>A digit of the built-in font, in dots.</summary>
    private const int DigitWidth = 5, DigitHeight = 7;

    /// <exception cref="PanelRefused">With the reason.</exception>
    internal static string Write(CursorDefinition cursor)
    {
        try
        {
            Count(cursor.Strokes.Count, MostStrokes, "strokes");
            return Rust.Struct(
                "CursorDefinition",
                ("strokes", Rust.Slice(cursor.Strokes.Select(Write))),
                ("badge", Write(cursor.Badge)),
                ("name", Write(cursor.Name, cursor.Badge)),
                ("ring", Write(cursor.Ring)));
        }
        catch (PanelRefused refused)
        {
            throw new PanelRefused($"Cursor: {refused.Message}");
        }
    }

    internal static string Write(UiList<PointerDisc> discs)
    {
        Count(discs.Count, MostRounds, "discs");
        return Rust.Slice(discs.Select(disc => Rust.Struct(
            "PointerDisc",
            ("radius", Size(disc.Radius, Reach)),
            ("color", Write(disc.Color)))));
    }

    internal static string FrameWidth(double width) => Size(width, WidestFrame);

    private static string Write(CursorStroke stroke)
    {
        Require(stroke.From != stroke.To, "a stroke has no length");
        return Rust.Struct(
            "CursorStroke",
            ("from", Write(stroke.From)),
            ("to", Write(stroke.To)),
            ("width", Size(stroke.Width, Reach)),
            ("ink", Write(stroke.Ink)));
    }

    private static string Write(CursorBadge badge)
    {
        var rust = Rust.Struct(
            "CursorBadge",
            ("at", Write(badge.At)),
            ("padding", Write(badge.Padding)),
            ("radius", Size(badge.CornerRadius, Reach)),
            ("border", Size(badge.Border, Reach)),
            ("dot", Size(badge.Dot, WidestDot)),
            ("fill", Write(badge.Fill)),
            ("edge", Write(badge.Edge)),
            ("ink", Write(badge.Ink)));
        var half = Math.Min((DigitWidth * badge.Dot / 2) + badge.Padding.X, (DigitHeight * badge.Dot / 2) + badge.Padding.Y);
        Require(badge.CornerRadius <= half, $"the badge's corner {badge.CornerRadius} is over half its side, {half}");
        Require(badge.Border <= half, $"the badge's border {badge.Border} is over half its side, {half}");
        return rust;
    }

    private static string Write(CursorName name, CursorBadge badge)
    {
        var rust = Rust.Struct(
            "CursorName",
            ("font", PanelWriter.Name(name.Type)),
            ("margin", Size(name.Margin, Reach)),
            ("gap", Size(name.Gap, Reach)),
            ("end", Size(name.End, Reach)),
            ("radius", Size(name.CornerRadius, Reach)),
            ("most", Size(name.Most, WidestName)),
            ("fill", Write(name.Fill)),
            ("ink", Write(name.Ink)));
        var half = (DigitHeight * badge.Dot / 2) + badge.Padding.Y + name.Margin;
        Require(name.CornerRadius <= half, $"the name's corner {name.CornerRadius} is over half its height, {half}");
        return rust;
    }

    private static string Write(CursorRing ring)
    {
        Count(ring.Bands.Count, MostRounds, "bands");
        return Rust.Struct(
            "CursorRing",
            ("bands", Rust.Slice(ring.Bands.Select(Write))),
            ("release", PanelWriter.Ease(ring.Release)));
    }

    private static string Write(RingBand band)
    {
        var rust = Rust.Struct(
            "RingBand",
            ("radius", Size(band.Radius, Reach)),
            ("width", Size(band.Width, Reach)),
            ("ink", Write(band.Ink)));
        Require(band.Width <= band.Radius, $"a band is wider than its radius {band.Radius}");
        return rust;
    }

    private static string Write(CursorInk ink) => ink switch
    {
        CursorInk.Fixed(var color) => $"CursorInk::Fixed({Write(color)})",
        CursorInk.Accent => "CursorInk::Accent",
        _ => throw new PanelRefused($"no ink {ink.GetType().Name} is known"),
    };

    private static string Write(FineColor color)
    {
        float[] channels = [color.R, color.G, color.B];
        Require(channels.All(v => v is >= 0 and <= 1), $"{color} is no color, 0 to 1");
        return Rust.Array([.. channels.Select(Rust.Float)]);
    }

    private static string Write(CursorPoint point)
    {
        Require(point is { X: >= 0 and <= Reach, Y: >= 0 and <= Reach }, $"{point} is no place from 0 to {Reach}");
        return Rust.Array(Rust.Float(point.X), Rust.Float(point.Y));
    }

    private static string Size(double px, double most)
    {
        Require(px > 0 && px <= most, $"{px} is no size over 0 and up to {most}");
        return Rust.Float(px);
    }

    private static void Count(int count, int most, string what) =>
        Require(count >= 1 && count <= most, $"there are {count} {what}, not 1 to {most}");

    private static void Require(bool holds, string otherwise)
    {
        if (!holds)
        {
            throw new PanelRefused(otherwise);
        }
    }
}
