// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// Where a new window's corner goes, in global logical pixels; null when the placement does not
/// apply to the window (<see cref="OverParent"/> to a window without a parent, say). kokeWM
/// keeps every window reachable on an output whatever the placement says.
/// </summary>
public sealed class Placement
{
    /// <summary>How far each new window of a cascade goes right and down, in logical pixels (FloatingPolicy's).</summary>
    public const double DefaultStep = 32;

    // The most steps a cascade takes before it starts over.
    const int CascadeSteps = 1024;

    readonly Func<NewWindow, (double X, double Y)?> _place;

    /// <summary>The placement <paramref name="place"/> computes.</summary>
    public Placement(Func<NewWindow, (double X, double Y)?> place)
    {
        _place = place;
    }

    /// <summary>Where <paramref name="window"/>'s corner goes, or null when this placement does not apply.</summary>
    public (double X, double Y)? Where(NewWindow window) => _place(window);

    /// <summary>This placement, or <paramref name="other"/> where this one does not apply.</summary>
    public Placement Or(Placement other) => new(w => Where(w) ?? other.Where(w));

    /// <summary>The corner at (<paramref name="x"/>, <paramref name="y"/>).</summary>
    public static Placement At(double x, double y) => new(_ => (x, y));

    /// <summary>
    /// The first free step of a cascade from the top left of the usable part of the window's
    /// output, <paramref name="step"/> pixels right and down each; a step is free when no window
    /// has its corner there but those the policy or their group hid (on a workspace not shown, say). The cascade
    /// starts over where the window would not fit (by its size, or half of the usable part each
    /// way when it has none). FloatingPolicy places this way.
    /// </summary>
    public static Placement Cascade(double step = DefaultStep) => new(w =>
    {
        if (w.Output?.Usable is not { } area) return null;
        double width = w.Size?.Width ?? area.Width / 2, height = w.Size?.Height ?? area.Height / 2;
        for (int k = 0; k < CascadeSteps; k++)
        {
            double x = area.X + step * k, y = area.Y + step * k;
            if (k > 0 && (x + width > area.X + area.Width || y + height > area.Y + area.Height)) break;
            bool taken = w.World.Windows.Any(o =>
                !o.HiddenByPolicy && !w.World.HiddenByGroup(o) && Math.Abs(o.Rect.X - x) < 0.5 && Math.Abs(o.Rect.Y - y) < 0.5);
            if (!taken) return (x, y);
        }
        return (area.X, area.Y);
    });

    /// <summary>
    /// A dialog over the middle of its parent, or <paramref name="step"/> pixels right and down
    /// from its parent's corner before it has a size; does not apply to a window without a parent.
    /// </summary>
    public static Placement OverParent(double step = DefaultStep) => new(w =>
    {
        if (w.Parent?.Rect is not { } parent) return null;
        return w.Size is { } size
            ? (parent.X + (parent.Width - size.Width) / 2, parent.Y + (parent.Height - size.Height) / 2)
            : (parent.X + step, parent.Y + step);
    });

    /// <summary>
    /// The window in the middle of the usable part of its output (by its size, or half of the
    /// usable part each way when it has none).
    /// </summary>
    public static Placement Centered() => new(w =>
    {
        if (w.Output?.Usable is not { } area) return null;
        double width = w.Size?.Width ?? area.Width / 2, height = w.Size?.Height ?? area.Height / 2;
        return (area.X + (area.Width - width) / 2, area.Y + (area.Height - height) / 2);
    });
}
