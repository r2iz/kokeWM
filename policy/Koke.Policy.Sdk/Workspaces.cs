// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// Workspaces on a grid of <paramref name="columns"/> × <paramref name="rows"/> per monitor
/// (Wayfire's): each monitor shows one of its workspaces, and the windows of the others are
/// hidden (<see cref="Changes.Hide"/>; m2-plan 3.19: kokeWM knows of no workspace). It follows
/// the world kokeWM sends to tell which window is on which workspace:
/// <list type="bullet">
/// <item>A window it has not seen (a new one, or one a policy before it hid) goes on the
/// workspace its monitor shows.</item>
/// <item>A window that went onto another monitor goes back onto the workspace it had there if
/// kokeWM had moved it off that monitor (which went, and came back); else a shown one onto the
/// workspace shown there (the user dragged it, say), a hidden one onto the same place of the
/// grid there (kokeWM moved it off a monitor that went).</item>
/// <item>A window on no output keeps its workspace.</item>
/// </list>
/// Each window's workspace is kept in its tag, which kokeWM keeps across the policy's restarts
/// (<see cref="Recall"/> reads it back): <c>ws=C,R</c>, and while kokeWM keeps the window off a
/// monitor that went, <c>ws=C,R;away=C,R;shows=C,R;from=M</c> (its workspace there, the one that
/// monitor showed, and the monitor's <see cref="Monitor.Fingerprint"/>; the monitor is also the
/// window's home, until the window is placed back).
/// </summary>
sealed class Workspaces(int columns, int rows)
{
    /// <summary>A workspace's place on the grid, (0, 0) at the top left.</summary>
    readonly record struct Cell(int Column, int Row);

    /// <summary>
    /// The monitor kokeWM keeps a window off (it went), the workspace the window had there and the
    /// one the monitor showed.
    /// </summary>
    readonly record struct Away(Monitor Monitor, Cell Cell, Cell Shown);

    /// <summary>A window's monitor and workspace, and where it is away from.</summary>
    readonly record struct Seat(Monitor Monitor, Cell Cell, Away? Away);

    // The workspace each monitor shows (those not here show (0, 0)), kept for monitors that go
    // and come back.
    readonly Dictionary<Monitor, Cell> _shown = [];
    readonly Dictionary<WindowId, Seat> _seats = [];

    /// <summary>
    /// Shows the workspace <paramref name="dx"/> columns and <paramref name="dy"/> rows from the
    /// one shown on the output under the pointer (else the focused window's, else the first), and
    /// focuses its front window; nothing past the edge of the grid.
    /// </summary>
    public void Switch(Changes changes, int dx, int dy)
    {
        Follow(changes);
        if (changes.World.OutputForNewWindow() is not { } output) return;
        var monitor = Monitor.Of(output.Identity);
        if (Step(Shown(monitor), dx, dy) is { } cell) Show(changes, monitor, cell, front: null);
    }

    /// <summary>
    /// As <see cref="Switch"/> on the focused window's monitor, and the focused window goes
    /// along in front; without a focused window, <see cref="Switch"/>.
    /// </summary>
    public void TakeAlong(Changes changes, int dx, int dy)
    {
        Follow(changes);
        if (changes.World.WindowFocus is not { } focused || !_seats.TryGetValue(focused, out var seat))
        {
            Switch(changes, dx, dy);
            return;
        }
        if (Step(Shown(seat.Monitor), dx, dy) is not { } cell) return;
        _seats[focused] = seat with { Cell = cell, Away = null };
        Show(changes, seat.Monitor, cell, front: focused);
    }

    /// <summary>The policy let window <paramref name="id"/> be activated: its monitor shows its workspace, with it in front.</summary>
    public void Activated(Changes changes, WindowId id)
    {
        Follow(changes);
        if (_seats.TryGetValue(id, out var seat) && seat.Cell != Shown(seat.Monitor))
            Show(changes, seat.Monitor, seat.Cell, front: id);
    }

    /// <summary>
    /// Learns the workspaces of the windows of <paramref name="world"/> it has not seen from their
    /// tags (a policy that restarted), and for each of their outputs whose workspace it does not
    /// know, which it shows: that of its front window that is shown, else the first one without
    /// windows. A monitor they are away from shows what their tags say it showed. A window whose
    /// tag says it was away from the monitor it is on now came back while the policy was away
    /// (kokeWM's FloatingPolicy placed it back, which dropped its home): it is on the workspace it
    /// had there, and that monitor shows what it showed before it went.
    /// </summary>
    public void Recall(World world)
    {
        var recalled = new List<(WindowInfo Window, Monitor Monitor)>();
        var cameBack = new List<(Monitor Monitor, Cell Shown)>();
        foreach (var window in world.Windows)
        {
            if (_seats.ContainsKey(window.Id) || Monitor.On(world, window.Output) is not { } monitor
                || Parse(window.Tag) is not { } kept) continue;
            var (cell, away) = (kept.Cell, (Away?)null);
            if (kept.Away is { } left && window.Home is { } home)
                away = new Away(Monitor.Of(home.Head), left.Cell, left.Shown);
            else if (kept.Away is { From: { } from } back && from == monitor.Fingerprint())
            {
                cell = back.Cell;
                cameBack.Add((monitor, back.Shown));
            }
            _seats[window.Id] = new Seat(monitor, cell, away);
            recalled.Add((window, monitor));
        }
        foreach (var (monitor, shown) in cameBack) _shown.TryAdd(monitor, shown);
        foreach (var monitor in recalled.Select(r => r.Monitor).Distinct().Where(m => !_shown.ContainsKey(m)))
        {
            var front = world.Stack
                .Select(id => recalled.FirstOrDefault(r => r.Window.Id == id && r.Monitor == monitor).Window)
                .FirstOrDefault(w => w is { HiddenByPolicy: false });
            _shown[monitor] = front is not null ? _seats[front.Id].Cell : FirstEmpty(monitor);
        }
        foreach (var away in recalled.Select(r => _seats[r.Window.Id].Away).OfType<Away>())
            _shown.TryAdd(away.Monitor, away.Shown);
    }

    /// <summary>
    /// Learns from <paramref name="changes"/>' world which window is on which workspace (see the
    /// class), and hides the windows of the workspaces not shown and shows the others.
    /// </summary>
    public void Follow(Changes changes)
    {
        var world = changes.World;
        var present = world.Windows.Select(w => w.Id).ToHashSet();
        foreach (var gone in _seats.Keys.Where(id => !present.Contains(id)).ToList()) _seats.Remove(gone);
        foreach (var window in world.Windows)
        {
            if (Monitor.On(world, window.Output) is not { } monitor) continue;
            _seats[window.Id] = _seats.TryGetValue(window.Id, out var seat)
                ? Followed(seat, window, monitor)
                : new Seat(monitor, Shown(monitor), null);
        }
        Enforce(changes);
    }

    // Where `window`, which `seat` says was, is now that the world shows it on `monitor`.
    Seat Followed(Seat seat, WindowInfo window, Monitor monitor)
    {
        if (seat.Monitor != monitor)
        {
            var cell = seat.Away is { } away && away.Monitor == monitor ? away.Cell
                : window.HiddenByPolicy ? seat.Cell
                : Shown(monitor);
            var movedOff = window.Home is { } home && Monitor.Of(home.Head) == seat.Monitor;
            seat = new Seat(monitor, cell, seat.Away ?? (movedOff ? new Away(seat.Monitor, seat.Cell, Shown(seat.Monitor)) : null));
        }
        // kokeWM drops a window's home once it is placed onto its monitor, or moved onto another
        // output (2026-11-18; before, any place dropped it): one moved about on the output it went
        // to keeps its place away.
        bool settled = window.Home is null || seat.Away?.Monitor == monitor;
        return settled ? seat with { Away = null } : seat;
    }

    // Shows `cell` on `monitor`, with `front` raised and focused; without one, the front window
    // there that is not minimized is focused.
    void Show(Changes changes, Monitor monitor, Cell cell, WindowId? front)
    {
        _shown[monitor] = cell;
        Enforce(changes);
        if (front is { } window)
        {
            changes.Raise(window).Focus(window);
            return;
        }
        var top = changes.World.Stack
            .Where(id => _seats.TryGetValue(id, out var seat) && seat.Monitor == monitor && seat.Cell == cell
                && changes.World.Window(id) is { Minimized: false })
            .Select(id => (WindowId?)id)
            .FirstOrDefault();
        if (top is { } shown) changes.Focus(shown);
    }

    // Hides the windows of the workspaces not shown and shows the others, and tags each with its
    // workspace.
    void Enforce(Changes changes)
    {
        var wrong = changes.World.Windows
            .Where(w => _seats.TryGetValue(w.Id, out var seat) && w.HiddenByPolicy == (seat.Cell == Shown(seat.Monitor)))
            .Select(w => (w.Id, Show: w.HiddenByPolicy))
            .ToList();
        foreach (var (id, show) in wrong)
        {
            if (show) changes.Show(id);
            else changes.Hide(id);
        }
        var seated = changes.World.Windows.Where(w => _seats.ContainsKey(w.Id)).Select(w => w.Id).ToList();
        foreach (var id in seated) changes.Tag(id, TagOf(_seats[id]));
    }

    Cell Shown(Monitor monitor) => _shown.GetValueOrDefault(monitor);

    // The first workspace of `monitor` (row by row) without windows, else the first.
    Cell FirstEmpty(Monitor monitor)
    {
        var used = _seats.Values.Where(s => s.Monitor == monitor).Select(s => s.Cell).ToHashSet();
        return Enumerable.Range(0, rows)
            .SelectMany(row => Enumerable.Range(0, columns).Select(column => new Cell(column, row)))
            .FirstOrDefault(cell => !used.Contains(cell));
    }

    static string TagOf(Seat seat) => seat.Away is { } away
        ? $"ws={Text(seat.Cell)};away={Text(away.Cell)};shows={Text(away.Shown)};from={away.Monitor.Fingerprint()}"
        : $"ws={Text(seat.Cell)}";

    static string Text(Cell cell) => $"{cell.Column},{cell.Row}";

    // The workspace a tag of TagOf's holds, and where the window is away from (the monitor's
    // fingerprint, if the tag names it), if the tag is one and its workspaces are on the grid.
    (Cell Cell, (Cell Cell, Cell Shown, string? From)? Away)? Parse(string tag)
    {
        var fields = new Dictionary<string, Cell>();
        string? from = null;
        foreach (var field in tag.Split(';'))
        {
            var parts = field.Split('=');
            if (parts.Length != 2) return null;
            if (parts[0] == "from" && from is null && parts[1].Length > 0)
            {
                from = parts[1];
                continue;
            }
            if (CellOf(parts[1]) is not { } cell || !fields.TryAdd(parts[0], cell)) return null;
        }
        if (!fields.TryGetValue("ws", out var ws)) return null;
        bool away = fields.TryGetValue("away", out var awayCell), shows = fields.TryGetValue("shows", out var shown);
        if (away != shows || fields.Count != (away ? 3 : 1) || (from is not null && !away)) return null;
        return (ws, away ? (awayCell, shown, from) : null);
    }

    // The cell "C,R" names, if it is on the grid.
    Cell? CellOf(string text)
    {
        var parts = text.Split(',');
        if (parts.Length != 2 || !Digits(parts[0], out int column) || !Digits(parts[1], out int row)) return null;
        bool on = column >= 0 && column < columns && row >= 0 && row < rows;
        return on ? new Cell(column, row) : null;
    }

    static bool Digits(string text, out int value) =>
        int.TryParse(text, System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out value);

    // The workspace that far from `from`, if it is on the grid and not `from`.
    Cell? Step(Cell from, int dx, int dy)
    {
        var to = new Cell(from.Column + dx, from.Row + dy);
        bool on = to.Column >= 0 && to.Column < columns && to.Row >= 0 && to.Row < rows;
        return on && to != from ? to : null;
    }
}
