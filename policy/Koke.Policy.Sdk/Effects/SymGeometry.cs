// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>A point or a vector of <see cref="Sym"/>s, logical pixels unless said otherwise.</summary>
public readonly struct SymVec2
{
    /// <summary>The vector (<paramref name="x"/>, <paramref name="y"/>).</summary>
    public SymVec2(Sym x, Sym y)
    {
        X = x;
        Y = y;
    }

    /// <summary>Rightwards.</summary>
    public Sym X { get; }

    /// <summary>Downwards.</summary>
    public Sym Y { get; }

#pragma warning disable CS1591 // The operators are C#'s.
    public static SymVec2 operator +(SymVec2 a, SymVec2 b) => new(a.X + b.X, a.Y + b.Y);

    public static SymVec2 operator -(SymVec2 a, SymVec2 b) => new(a.X - b.X, a.Y - b.Y);

    public static SymVec2 operator -(SymVec2 a) => new(-a.X, -a.Y);

    public static SymVec2 operator *(SymVec2 a, Sym k) => new(a.X * k, a.Y * k);

    public static SymVec2 operator /(SymVec2 a, Sym k) => new(a.X / k, a.Y / k);
#pragma warning restore CS1591

    /// <summary><paramref name="then"/> where <paramref name="condition"/> holds, else <paramref name="otherwise"/>.</summary>
    public static SymVec2 Select(SymBool condition, SymVec2 then, SymVec2 otherwise) =>
        new(Sym.Select(condition, then.X, otherwise.X), Sym.Select(condition, then.Y, otherwise.Y));

    /// <summary>Throws: symbolic values have no value to compare while recording.</summary>
    public override bool Equals(object? obj) => throw Sym.Unread("Equals");

    /// <summary>Throws: symbolic values have no value to hash while recording.</summary>
    public override int GetHashCode() => throw Sym.Unread("GetHashCode");

    /// <summary>Throws: symbolic values have no value to write while recording.</summary>
    public override string ToString() => throw Sym.Unread("ToString");
}

/// <summary>
/// A rectangle of <see cref="Sym"/>s by its edges, as kokeWM's rectangles are (koke-geom's: the
/// edges are what it holds, a width is right − left). An effect's drawn rectangle is given by its
/// edges too, so that a rectangle made like kokeWM's is the same to the last bit (J-5476).
/// </summary>
public readonly struct SymRect
{
    /// <summary>The rectangle of these edges.</summary>
    public SymRect(Sym left, Sym top, Sym right, Sym bottom)
    {
        Left = left;
        Top = top;
        Right = right;
        Bottom = bottom;
    }

    /// <summary>The left edge.</summary>
    public Sym Left { get; }

    /// <summary>The top edge.</summary>
    public Sym Top { get; }

    /// <summary>The right edge.</summary>
    public Sym Right { get; }

    /// <summary>The bottom edge.</summary>
    public Sym Bottom { get; }

    /// <summary>Right − left.</summary>
    public Sym Width => Right - Left;

    /// <summary>Bottom − top.</summary>
    public Sym Height => Bottom - Top;

    /// <summary>Its middle: left + width / 2, top + height / 2.</summary>
    public SymVec2 Center => new(Left + Width / 2.0, Top + Height / 2.0);

    /// <summary>The rectangle at (<paramref name="x"/>, <paramref name="y"/>) of this size, as kokeWM makes one of an origin and a size: right = x + width.</summary>
    public static SymRect FromOrigin(Sym x, Sym y, Sym width, Sym height) => new(x, y, x + width, y + height);

    /// <summary>This rectangle scaled by <paramref name="sx"/> across and <paramref name="sy"/> down about its middle, in the order of kokeWM's fx (scaled_about_middle).</summary>
    public SymRect ScaledAboutMiddle(Sym sx, Sym sy)
    {
        var (w, h) = (Width * sx, Height * sy);
        var middle = Center;
        return FromOrigin(middle.X - w / 2.0, middle.Y - h / 2.0, w, h);
    }

    /// <summary>This rectangle moved by <paramref name="by"/>.</summary>
    public SymRect Moved(SymVec2 by) => FromOrigin(Left + by.X, Top + by.Y, Width, Height);

    /// <summary><paramref name="then"/> where <paramref name="condition"/> holds, else <paramref name="otherwise"/>.</summary>
    public static SymRect Select(SymBool condition, SymRect then, SymRect otherwise) => new(
        Sym.Select(condition, then.Left, otherwise.Left),
        Sym.Select(condition, then.Top, otherwise.Top),
        Sym.Select(condition, then.Right, otherwise.Right),
        Sym.Select(condition, then.Bottom, otherwise.Bottom));

    /// <summary>Throws: symbolic values have no value to compare while recording.</summary>
    public override bool Equals(object? obj) => throw Sym.Unread("Equals");

    /// <summary>Throws: symbolic values have no value to hash while recording.</summary>
    public override int GetHashCode() => throw Sym.Unread("GetHashCode");

    /// <summary>Throws: symbolic values have no value to write while recording.</summary>
    public override string ToString() => throw Sym.Unread("ToString");
}
