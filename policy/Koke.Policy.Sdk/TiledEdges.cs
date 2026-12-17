// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// The edges of a window that touch a neighbour or the edge of its area, which its client is
/// told it is tiled at (<see cref="Command.SetTiled"/>, <see cref="Reply.Manage.Tiled"/>; stage 6).
/// </summary>
public readonly record struct TiledEdges(bool Top, bool Bottom, bool Left, bool Right)
{
    /// <summary>No edge: the window floats.</summary>
    public static TiledEdges None => default;

    /// <summary>Every edge: the window fills its part of a tiling layout.</summary>
    public static TiledEdges All => new(true, true, true, true);
}
