// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// The Alt+Tab cycle while the modifiers are held (FloatingPolicy's): it visits the windows
/// front to back (or back to front) as they were when it started, from the focused window,
/// minimized ones too, and those the policy hid unless <paramref name="includeHidden"/> is false
/// (the windows of workspaces not shown, say). The window it is on is shown, raised and focused,
/// and minimized or hidden again when the cycle moves on. Releasing the modifiers ends it where
/// it is.
/// </summary>
sealed class WindowCycle(bool includeHidden)
{
    // While it goes: the windows it visits, the window it is on, and what it did to show that one.
    List<WindowId>? _order;
    WindowId? _selected;
    bool _unminimized, _unhidden;

    /// <summary>Whether a cycle goes (its modifiers held).</summary>
    public bool Going => _order is not null;

    /// <summary>One step forward, or <paramref name="forward"/> false back; starts a cycle when none goes.</summary>
    public void Step(Changes changes, bool forward)
    {
        var world = changes.World;
        if (_order is null)
        {
            _order = [.. world.Stack];
            _selected = world.WindowFocus;
            _unminimized = _unhidden = false;
        }
        _order.RemoveAll(id => world.Window(id) is not { } window
            || ((window.HiddenByPolicy || world.HiddenByGroup(window)) && !includeHidden));
        if (_order.Count == 0)
        {
            End();
            return;
        }
        PutBack(changes);
        Select(changes, Next(forward));
    }

    /// <summary>The modifiers were released: the cycle ends on the window it is on.</summary>
    public void End()
    {
        _order = null;
        _selected = null;
    }

    /// <summary>Window <paramref name="id"/> went.</summary>
    public void Forget(WindowId id)
    {
        _order?.Remove(id);
        if (id != _selected) return;
        _selected = null;
        _unminimized = _unhidden = false;
    }

    // Minimizes or hides the selected window again if the cycle showed it.
    void PutBack(Changes changes)
    {
        if (_selected is not { } selected) return;
        if (_unminimized) changes.Minimize(selected);
        if (_unhidden) changes.Hide(selected);
        _unminimized = _unhidden = false;
    }

    WindowId Next(bool forward)
    {
        int count = _order!.Count;
        int at = _selected is { } selected ? _order.IndexOf(selected) : -1;
        int index = (at, forward) switch
        {
            (-1, true) => 0,
            (-1, false) => count - 1,
            (_, true) => (at + 1) % count,
            (_, false) => (at + count - 1) % count,
        };
        return _order[index];
    }

    void Select(Changes changes, WindowId id)
    {
        if (changes.World.Window(id) is { } window)
        {
            _unminimized = window.Minimized;
            _unhidden = window.HiddenByPolicy;
        }
        changes.Present(id);
        _selected = id;
    }
}
