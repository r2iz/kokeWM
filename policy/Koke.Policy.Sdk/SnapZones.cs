// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>An edge, or a corner, of an output's usable area.</summary>
public enum SnapEdge
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary>The top edge.</summary>
    Top = 1,
    /// <summary>The bottom edge.</summary>
    Bottom = 2,
    /// <summary>The left edge.</summary>
    Left = 3,
    /// <summary>The right edge.</summary>
    Right = 4,
    /// <summary>The top left corner.</summary>
    TopLeft = 5,
    /// <summary>The top right corner.</summary>
    TopRight = 6,
    /// <summary>The bottom left corner.</summary>
    BottomLeft = 7,
    /// <summary>The bottom right corner.</summary>
    BottomRight = 8,
}

/// <summary>Where a window a snap zone takes goes.</summary>
public abstract record SnapResult
{
    private protected SnapResult()
    {
    }

    /// <summary>It is maximized on the output.</summary>
    public sealed record Maximize : SnapResult;

    /// <summary>It fills this part (each 0 to 1) of the output's usable area, and goes back to its size when moved again.</summary>
    public sealed record Part(double X, double Y, double Width, double Height) : SnapResult;
}

/// <summary>
/// A snap zone the policy declares (<see cref="Command.DeclareSnapZones"/>): a move dropped with
/// the pointer in its band snaps the window there.
/// </summary>
public sealed record SnapZone(uint Id, SnapEdge Edge, SnapResult Result)
{
    /// <summary>How far into the usable area from the edge, in logical pixels (a panel outside the usable area counts too).</summary>
    public double Depth { get; init; } = 10;

    /// <summary>At a corner: how far along each edge, in logical pixels.</summary>
    public double Corner { get; init; }

    /// <summary>It snaps where another output lies past the edge too.</summary>
    public bool InnerEdges { get; init; }

    /// <summary>The monitors it is on (a head matches on the fields it gives); empty: every output.</summary>
    public IReadOnlyList<HeadIdentity> Outputs { get; init; } = [];

    /// <summary>How the window goes there; null: not specified (at once by default).</summary>
    public Transition? Transition { get; init; }

    /// <summary>Whether <paramref name="other"/> is the same zone.</summary>
    public bool Equals(SnapZone? other) =>
        other is not null && Id == other.Id && Edge == other.Edge && Result == other.Result && Depth == other.Depth
        && Corner == other.Corner && InnerEdges == other.InnerEdges && Outputs.SequenceEqual(other.Outputs)
        && Transition == other.Transition;

    /// <inheritdoc/>
    public override int GetHashCode() => HashCode.Combine(Id, Edge, Result);

    /// <summary>
    /// Wayfire's move snapping: the top edge maximizes, the left and right edges take halves, the
    /// corners quarters (<paramref name="corner"/> logical pixels along each edge), all
    /// <paramref name="depth"/> deep; the sides and corners snap at the edges between outputs too.
    /// Zones 1 to 7.
    /// </summary>
    public static IReadOnlyList<SnapZone> Wayfire(double depth = 10, double corner = 50) =>
    [
        new(1, SnapEdge.Top, new SnapResult.Maximize()) { Depth = depth },
        new(2, SnapEdge.Left, new SnapResult.Part(0, 0, 0.5, 1)) { Depth = depth, InnerEdges = true },
        new(3, SnapEdge.Right, new SnapResult.Part(0.5, 0, 0.5, 1)) { Depth = depth, InnerEdges = true },
        new(4, SnapEdge.TopLeft, new SnapResult.Part(0, 0, 0.5, 0.5)) { Depth = depth, Corner = corner, InnerEdges = true },
        new(5, SnapEdge.TopRight, new SnapResult.Part(0.5, 0, 0.5, 0.5)) { Depth = depth, Corner = corner, InnerEdges = true },
        new(6, SnapEdge.BottomLeft, new SnapResult.Part(0, 0.5, 0.5, 0.5)) { Depth = depth, Corner = corner, InnerEdges = true },
        new(7, SnapEdge.BottomRight, new SnapResult.Part(0.5, 0.5, 0.5, 0.5)) { Depth = depth, Corner = corner, InnerEdges = true },
    ];
}
