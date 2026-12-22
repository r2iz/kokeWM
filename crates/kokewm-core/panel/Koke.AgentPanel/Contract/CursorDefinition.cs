// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel;

/// <summary>
/// An agent's pointer, in logical pixels from its hotspot to the right and down. Near the
/// right and bottom edges of an output, kokeWM turns it inward around the hotspot.
/// </summary>
public sealed record CursorDefinition
{
    /// <summary>Its form, back to front.</summary>
    public required UiList<CursorStroke> Strokes { get; init; }

    /// <summary>The agent's number.</summary>
    public required CursorBadge Badge { get; init; }

    /// <summary>The name the agent gave itself, if any, after its number.</summary>
    public required CursorName Name { get; init; }

    /// <summary>What shows that it holds a button.</summary>
    public required CursorRing Ring { get; init; }
}

/// <summary>A place from the hotspot, or a distance on each axis.</summary>
public readonly record struct CursorPoint(double X, double Y);

/// <summary>A line with round ends.</summary>
public sealed record CursorStroke(CursorPoint From, CursorPoint To, double Width, CursorInk Ink);

/// <summary>A box around the agent's number, which is in the built-in font of 5 by 7 dots.</summary>
public sealed record CursorBadge
{
    /// <summary>The corner next to the hotspot.</summary>
    public required CursorPoint At { get; init; }

    /// <summary>On each side of the number, and over and under it.</summary>
    public required CursorPoint Padding { get; init; }

    /// <summary>At most half the shorter side of the box around one digit.</summary>
    public required double CornerRadius { get; init; }

    /// <summary>The width of the border, inside the box.</summary>
    public required double Border { get; init; }

    /// <summary>The side of a dot of the font.</summary>
    public required double Dot { get; init; }

    /// <summary>Under the number.</summary>
    public required CursorInk Fill { get; init; }

    /// <summary>The border's color.</summary>
    public required CursorInk Edge { get; init; }

    /// <summary>The number's color.</summary>
    public required CursorInk Ink { get; init; }
}

/// <summary>
/// A box behind the number's that also has the agent's name. It comes when the name is there
/// in its font; until then, and without a name, the number is alone.
/// </summary>
public sealed record CursorName
{
    /// <summary>The name's font.</summary>
    public required Type Type { get; init; }

    /// <summary>How far the box reaches out from under the number's, on every side.</summary>
    public required double Margin { get; init; }

    /// <summary>Between the number's box and the name.</summary>
    public required double Gap { get; init; }

    /// <summary>After the name.</summary>
    public required double End { get; init; }

    /// <summary>At most half the box's height.</summary>
    public required double CornerRadius { get; init; }

    /// <summary>The width a name is cut at.</summary>
    public required double Most { get; init; }

    /// <summary>Under the name.</summary>
    public required CursorInk Fill { get; init; }

    /// <summary>The name's color.</summary>
    public required CursorInk Ink { get; init; }
}

/// <summary>
/// Bands around the hotspot, back to front: whole while a button is held, and faded by
/// <paramref name="Release"/>, as <see cref="ButtonMotion"/> limits it, once it is let go.
/// </summary>
public sealed record CursorRing(UiList<RingBand> Bands, UiAnimation.Timed Release);

/// <summary>A band <paramref name="Width"/> wide inside the circle of <paramref name="Radius"/>.</summary>
public sealed record RingBand(double Radius, double Width, CursorInk Ink);

/// <summary>A disc around the hotspot of the user's pointer.</summary>
public sealed record PointerDisc(double Radius, FineColor Color);

/// <summary>An opaque color with channels from 0 to 1, finer than the 8 bits of a <see cref="UiColor"/>.</summary>
public readonly record struct FineColor(float R, float G, float B);

/// <summary>A color of an agent's pointer.</summary>
public abstract record CursorInk
{
    private CursorInk()
    {
    }

    /// <summary>Always the same.</summary>
    public sealed record Fixed(FineColor Color) : CursorInk;

    /// <summary>The one of <see cref="Palette"/> for the pointer's grant.</summary>
    public sealed record Accent : CursorInk;
}
