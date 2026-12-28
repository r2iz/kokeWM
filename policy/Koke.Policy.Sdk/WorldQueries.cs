// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>What a policy looks up in the world kokeWM sent.</summary>
public static class WorldQueries
{
    /// <summary>Window <paramref name="id"/>, or null when the world has no such window.</summary>
    public static WindowInfo? Window(this World world, WindowId? id) =>
        id is { } wanted ? world.Windows.FirstOrDefault(w => w.Id == wanted) : null;

    /// <summary>The window that has the focus, if one has.</summary>
    public static WindowInfo? Focused(this World world) => world.Window(world.WindowFocus);

    /// <summary>Output <paramref name="id"/>, or null when the world has no such output.</summary>
    public static OutputInfo? Output(this World world, OutputId? id) =>
        id is { } wanted ? world.Outputs.FirstOrDefault(o => o.Id == wanted) : null;

    /// <summary>
    /// Whether <paramref name="window"/>'s group hides it (stage 2): its group is declared for an
    /// output there and its output shows another (or it is on none). kokeWM does not draw it.
    /// </summary>
    public static bool HiddenByGroup(this World world, WindowInfo window)
    {
        if (window.Group is not { } group || world.Groups.FirstOrDefault(g => g.Id == group) is not { } decl) return false;
        if (!world.Outputs.Any(o => decl.Output is null || Names(decl.Output, o.Identity))) return false;
        return world.Output(window.Output)?.ActiveGroup != group;
    }

    /// <summary>Whether <paramref name="window"/> is drawn: not minimized, not hidden by the policy, nor by its group.</summary>
    public static bool Shows(this World world, WindowInfo window) =>
        !window.Minimized && !window.HiddenByPolicy && !world.HiddenByGroup(window);

    // Whether `head` names the monitor `output` is: each field it gives is the output's.
    static bool Names(HeadIdentity head, HeadIdentity output) =>
        (head.Make.Length == 0 || head.Make == output.Make)
        && (head.Model.Length == 0 || head.Model == output.Model)
        && (head.Serial.Length == 0 || head.Serial == output.Serial)
        && (head.Connector.Length == 0 || head.Connector == output.Connector);

    /// <summary>The output whose rectangle holds the pointer, if one does.</summary>
    public static OutputInfo? OutputUnderPointer(this World world)
    {
        var p = world.Pointer;
        return world.Outputs.FirstOrDefault(o =>
            o.Rect is var r && r.X <= p.X && p.X < r.X + r.Width && r.Y <= p.Y && p.Y < r.Y + r.Height);
    }

    /// <summary>
    /// Whether <paramref name="output"/> is no monitor but an output kokeWM made for a share of the
    /// screen, which nobody sees but those the screen is shared with. A window goes there only as the user sends
    /// it: a <see cref="Changes.Place(WindowId, Rect)"/> over it takes none there, only moves one that is on it.
    /// </summary>
    public static bool IsVirtual(this OutputInfo output) => Monitor.Of(output.Identity).IsVirtual;

    /// <summary>
    /// The monitor a new window goes on: the one under the pointer, else the focused window's,
    /// else the first; null without monitors. A virtual output (<see cref="IsVirtual"/>) is none:
    /// what goes there is shown to others.
    /// </summary>
    public static OutputInfo? OutputForNewWindow(this World world) =>
        UnlessVirtual(world.OutputUnderPointer())
        ?? UnlessVirtual(world.Output(world.Focused()?.Output))
        ?? world.Outputs.FirstOrDefault(o => !o.IsVirtual());

    static OutputInfo? UnlessVirtual(OutputInfo? output) => output?.IsVirtual() == false ? output : null;

    /// <summary>
    /// The outputs a window that is on <paramref name="now"/> can be on when it is placed at
    /// <paramref name="rect"/>, as kokeWM judges it: coordinates alone take no window to a virtual output
    /// (<see cref="IsVirtual"/>), so it stays on the one it is on while it is over it, and goes to the monitors
    /// else.
    /// </summary>
    static IEnumerable<OutputInfo> InReach(this World world, Rect rect, OutputId? now) =>
        world.Output(now) is { } on && on.IsVirtual() && Overlap(rect, on.Rect) > 0
            ? [on]
            : world.Outputs.Where(o => !o.IsVirtual());

    /// <summary>
    /// The output a window that was on <paramref name="now"/> is on at <paramref name="rect"/>, as kokeWM tells it
    /// (<see cref="WindowInfo.Output"/>): of those in reach, the one it overlaps most, the last of equals; null
    /// when it overlaps none.
    /// </summary>
    internal static OutputInfo? OutputOf(this World world, Rect rect, OutputId? now)
    {
        OutputInfo? on = null;
        double most = 0;
        foreach (var output in world.InReach(rect, now))
        {
            double area = Overlap(rect, output.Rect);
            if (area > 0 && area >= most)
            {
                most = area;
                on = output;
            }
        }
        return on;
    }

    /// <summary>
    /// The output a window that was on <paramref name="now"/> is on at <paramref name="rect"/> for its home, as
    /// kokeWM judges it: of those in reach, the one it overlaps more than any other; null when it overlaps none,
    /// or two equally (outputs that overlap each other, as while a monitor comes back where another still is).
    /// </summary>
    internal static OutputInfo? SoleOutputOf(this World world, Rect rect, OutputId? now)
    {
        OutputInfo? on = null;
        double most = 0;
        bool tied = false;
        foreach (var output in world.InReach(rect, now))
        {
            double area = Overlap(rect, output.Rect);
            if (area <= 0 || area < most) continue;
            tied = area == most;
            if (!tied)
            {
                most = area;
                on = output;
            }
        }
        return tied ? null : on;
    }

    // How much of `rect` `o` holds.
    static double Overlap(Rect rect, Rect o)
    {
        double across = Math.Min(rect.X + rect.Width, o.X + o.Width) - Math.Max(rect.X, o.X);
        double down = Math.Min(rect.Y + rect.Height, o.Y + o.Height) - Math.Max(rect.Y, o.Y);
        return Math.Max(across, 0) * Math.Max(down, 0);
    }
}
