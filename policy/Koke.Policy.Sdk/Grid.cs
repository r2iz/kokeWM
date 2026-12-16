// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>A slot of Wayfire's grid, numbered as the keypad lays its digits out.</summary>
public enum GridSlot
{
    /// <summary>The bottom left quarter.</summary>
    BottomLeft = 1,
    /// <summary>The bottom half.</summary>
    Bottom = 2,
    /// <summary>The bottom right quarter.</summary>
    BottomRight = 3,
    /// <summary>The left half.</summary>
    Left = 4,
    /// <summary>All of it: the window is maximized.</summary>
    Center = 5,
    /// <summary>The right half.</summary>
    Right = 6,
    /// <summary>The top left quarter.</summary>
    TopLeft = 7,
    /// <summary>The top half.</summary>
    Top = 8,
    /// <summary>The top right quarter.</summary>
    TopRight = 9,
}

/// <summary>
/// Wayfire's grid (stage 2): the focused window goes into a slot of the usable area of the
/// output it is on (<see cref="Put"/>), with a transition, and back to the place it had before its
/// first slot (<see cref="Restore"/>). The middle slot maximizes the window, and the restore takes
/// a maximized window out of its maximize (kokeWM keeps where it was). A window the middle slot
/// maximized and another slot then took out of its maximize goes back where it was before the
/// maximize.
/// </summary>
public sealed class Grid
{
    readonly Dictionary<WindowId, Rect> _before = [];

    /// <summary>The windows whose place in <see cref="_before"/> the middle slot remembered, no other slot since.</summary>
    readonly HashSet<WindowId> _maximizedFrom = [];

    /// <summary>A grid whose windows go with <paramref name="transition"/> (null: not specified).</summary>
    public Grid(Transition? transition)
    {
        Transition = transition;
    }

    /// <summary>How the windows go into their slots and back.</summary>
    public Transition? Transition { get; }

    /// <summary>The part of <paramref name="usable"/> that <paramref name="slot"/> is.</summary>
    public static Rect SlotOf(Rect usable, GridSlot slot)
    {
        int index = (int)slot - 1;
        int column = index % 3, row = 2 - index / 3;
        double halfW = usable.Width / 2, halfH = usable.Height / 2;
        var (x, w) = column switch
        {
            0 => (usable.X, halfW),
            1 => (usable.X, usable.Width),
            _ => (usable.X + halfW, usable.Width - halfW),
        };
        var (y, h) = row switch
        {
            0 => (usable.Y, halfH),
            1 => (usable.Y, usable.Height),
            _ => (usable.Y + halfH, usable.Height - halfH),
        };
        return new Rect(x, y, w, h);
    }

    /// <summary>
    /// The focused window goes into <paramref name="slot"/> of its output's usable area (a
    /// maximized one leaves its maximize first); nothing without a focused window on an output.
    /// </summary>
    public void Put(Changes changes, GridSlot slot)
    {
        if (changes.World.Focused() is not { } window) return;
        ForgetEndedMaximize(window);
        if (slot == GridSlot.Center)
        {
            if (window.State == WindowState.Normal && _before.TryAdd(window.Id, window.Rect))
                _maximizedFrom.Add(window.Id);
            changes.SetState(window.Id, WindowState.Maximized, Transition);
            return;
        }
        if (changes.World.Output(window.Output) is not { } output) return;
        if (window.State == WindowState.Normal) _before.TryAdd(window.Id, window.Rect);
        _maximizedFrom.Remove(window.Id);
        if (window.State != WindowState.Normal) changes.SetState(window.Id, WindowState.Normal, Transition);
        changes.Place(window.Id, SlotOf(output.Usable, slot), Transition);
    }

    /// <summary>
    /// The focused window leaves its maximize, or else goes back where it was before its first
    /// slot; nothing for a window the grid did not put anywhere. Leaving a maximize the middle slot
    /// made, the window is where it was before it (kokeWM keeps that place), so the grid forgets it.
    /// </summary>
    public void Restore(Changes changes)
    {
        if (changes.World.Focused() is not { } window) return;
        ForgetEndedMaximize(window);
        if (window.State == WindowState.Maximized)
        {
            if (_maximizedFrom.Remove(window.Id)) _before.Remove(window.Id);
            changes.SetState(window.Id, WindowState.Normal, Transition);
            return;
        }
        if (_before.Remove(window.Id, out var before)) changes.Place(window.Id, before, Transition);
    }

    /// <summary>
    /// The place the middle slot remembered for <paramref name="window"/> holds while that maximize
    /// lasts: one that ended without the grid (its client, a drag) leaves it stale, and it goes.
    /// </summary>
    void ForgetEndedMaximize(WindowInfo window)
    {
        if (window.State != WindowState.Maximized && _maximizedFrom.Remove(window.Id)) _before.Remove(window.Id);
    }

    /// <summary>Window <paramref name="id"/> went: the grid forgets where it was.</summary>
    public void Forget(WindowId id)
    {
        _before.Remove(id);
        _maximizedFrom.Remove(id);
    }
}
