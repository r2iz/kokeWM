// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.AgentPanel;

/// <summary>
/// A length in logical pixels: <paramref name="Px"/>, or that much added to the width of the
/// surface (the cards' column, or the badge).
/// </summary>
public readonly record struct Extent(bool Full, float Px)
{
    /// <summary>The surface's width.</summary>
    public static Extent Whole => new(true, 0);

    /// <summary>A fixed length.</summary>
    public static Extent Of(float px) => new(false, px);

    /// <summary>The surface's width without <paramref name="px"/>.</summary>
    public static Extent FullLess(float px) => new(true, 0 - px);
}
