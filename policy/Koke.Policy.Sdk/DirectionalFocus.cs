// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>A direction on the desktop.</summary>
public enum Direction
{
    /// <summary>Towards smaller x.</summary>
    Left,
    /// <summary>Towards larger x.</summary>
    Right,
    /// <summary>Towards smaller y.</summary>
    Up,
    /// <summary>Towards larger y.</summary>
    Down,
}

/// <summary>
/// The focus moved in a direction, by where the windows are in the world (kokeWM's own: Wayfire
/// has no keys for it). No keys are bound by default; a policy binds them, say
/// <c>.Bind("Mod+Left", DirectionalFocus.Toward(Direction.Left))</c>.
/// </summary>
public static class DirectionalFocus
{
    /// <summary>
    /// The shown window next to the focused one towards <paramref name="direction"/>: of the
    /// windows whose middle lies beyond the focused one's that way, one across from it (its span
    /// across the direction overlaps the focused one's) first, then the nearest by the distance
    /// of the middles along the direction plus twice the distance across it, then the frontmost.
    /// Null without a focused window, or without a window that way.
    /// </summary>
    public static WindowId? Neighbor(World world, Direction direction)
    {
        if (world.Focused() is not { } focused) return null;
        var from = focused.Rect;
        var (fx, fy) = Middle(from);
        WindowId? best = null;
        (int across, double distance, int front) bestScore = default;
        for (int front = 0; front < world.Stack.Count; front++)
        {
            if (world.Window(world.Stack[front]) is not { } window || window.Id == focused.Id || !world.Shows(window)) continue;
            var r = window.Rect;
            var (x, y) = Middle(r);
            var (along, across, overlaps) = direction switch
            {
                Direction.Left => (fx - x, Math.Abs(y - fy), Overlap(r.Y, r.Height, from.Y, from.Height)),
                Direction.Right => (x - fx, Math.Abs(y - fy), Overlap(r.Y, r.Height, from.Y, from.Height)),
                Direction.Up => (fy - y, Math.Abs(x - fx), Overlap(r.X, r.Width, from.X, from.Width)),
                _ => (y - fy, Math.Abs(x - fx), Overlap(r.X, r.Width, from.X, from.Width)),
            };
            if (along <= 0) continue;
            var score = (overlaps ? 0 : 1, along + 2 * across, front);
            if (best is null || score.CompareTo(bestScore) < 0)
            {
                best = window.Id;
                bestScore = score;
            }
        }
        return best;
    }

    /// <summary>
    /// A binding's callback that raises and focuses the <see cref="Neighbor"/> of the focused
    /// window towards <paramref name="direction"/>, if it has one.
    /// </summary>
    public static Action<Changes> Toward(Direction direction) => changes =>
    {
        if (Neighbor(changes.World, direction) is { } id) changes.Raise(id).Focus(id);
    };

    static (double, double) Middle(Rect r) => (r.X + r.Width / 2, r.Y + r.Height / 2);

    // Whether the spans [a, a + la) and [b, b + lb) overlap.
    static bool Overlap(double a, double la, double b, double lb) => a < b + lb && b < a + la;
}
