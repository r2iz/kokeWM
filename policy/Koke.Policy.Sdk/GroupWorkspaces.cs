// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// Workspaces on a grid of <paramref name="columns"/> × <paramref name="rows"/> per monitor
/// (Wayfire's) as kokeWM's groups (stage 2 of the contract, ADR-022 decision 10): each monitor
/// has a group per cell, whose id the monitor's fingerprint and the cell decide (so that a policy
/// that starts again, and a new generation, find them in the world, m4-stage2-freeze 7.6); kokeWM
/// shows on each output the windows of the group it shows. Each window keeps its workspace in its
/// tag too (<c>ws=C,R</c>, the first stage's), so that a policy of the first stage after it finds
/// them, and so that one of the second after a first-stage host makes the groups again from the
/// tags (J-159). A monitor that goes and comes back shows the workspace it showed (kokeWM shows
/// its first): a window kokeWM moved off it keeps in its tag, while it has its home there, the
/// workspace it had on it when it went and the one the monitor showed (the first stage's
/// <c>ws=C,R;away=C,R;shows=C,R;from=M</c>), so that a policy that starts again meanwhile knows
/// them too; once placed home it goes back into that workspace (whoever placed it).
/// </summary>
sealed class GroupWorkspaces(int columns, int rows)
{
    // The workspace each monitor showed when it was last seen, kept for monitors that go and come
    // back; and the monitors seen then, and the windows that had a home then.
    readonly Dictionary<Monitor, GroupId> _shown = [];
    HashSet<Monitor> _connected = [];
    HashSet<WindowId> _homed = [];

    /// <summary>
    /// The declarations a session opens with, on <paramref name="world"/> (it follows a reset of
    /// kokeWM's, and declares the groups whether the world has them or not): the groups of every
    /// monitor there and of those the world's groups name (a
    /// monitor that went keeps its groups); windows without one of them go into the group of their
    /// tag's workspace (shown again if the first stage hid them), or of the workspace their output
    /// shows; an output without one of them shows the workspace of its front window that is shown,
    /// else the first. A monitor that went shows, when it comes back, the workspace the tags of the
    /// windows away from it say it showed; a window back on it without a home goes back into the
    /// workspace its tag says it had there.
    /// </summary>
    public IReadOnlyList<Command> Opening(World world)
    {
        foreach (var window in world.Windows)
        {
            if (window.Home is not { } home) continue;
            var away = Monitor.Of(home.Head);
            if (TagCell(window.Tag, "shows") is { } shows && TagField(window.Tag, "from") == away.Fingerprint())
                _shown.TryAdd(away, Id(away, shows));
        }
        var monitors = world.Outputs.Select(o => Monitor.Of(o.Identity))
            .Concat(world.Groups.Where(g => g.Output is not null).Select(g => Monitor.Of(g.Output!)))
            .Distinct()
            .ToList();
        var changes = new Changes(world);
        GroupDecl[] groups = [.. monitors.SelectMany(Groups)];
        changes.DeclareGroups(groups);
        foreach (var output in world.Outputs.Where(o => Cell(changes.World, o.ActiveGroup, Monitor.Of(o.Identity)) is null))
        {
            var monitor = Monitor.Of(output.Identity);
            var front = world.Stack
                .Select(id => world.Window(id))
                .FirstOrDefault(w => w is { HiddenByPolicy: false, Minimized: false } && w.Output == output.Id && TagCell(w.Tag) is not null);
            changes.ActivateGroup(output.Id, Id(monitor, front is not null ? TagCell(front.Tag)!.Value : default));
        }
        foreach (var window in world.Windows)
        {
            if (Cell(changes.World, window.Group) is not null || Monitor.On(world, window.Output) is not { } monitor) continue;
            var tagged = TagCell(window.Tag);
            var cell = tagged ?? Cell(changes.World, changes.World.Output(window.Output)?.ActiveGroup) ?? default;
            changes.SetGroup(window.Id, Id(monitor, cell));
            if (tagged is not null && window.HiddenByPolicy) changes.Show(window.Id);
        }
        Rejoin(changes);
        Remember(changes.World);
        Tag(changes);
        // Always declared, the same groups too: the opening follows a reset, after which a batch
        // without a declaration of groups declares none (the host adds an empty one).
        return [new Command.DeclareGroups(groups), .. changes.Commands.Where(c => c is not Command.DeclareGroups)];
    }

    /// <summary>
    /// Follows <paramref name="changes"/>' world: a monitor without its groups (one that came) gets
    /// them (kokeWM shows the first on its output), one that came back shows the workspace it
    /// showed before it went, a window kokeWM moved off it that is home again (its home gone)
    /// goes back into the workspace it had there, a window settled on another monitor than its
    /// workspace's (without a home there: dragged, snapped or placed) joins the workspace that
    /// monitor shows (while its workspace's monitor is away, only one moved onto another output
    /// after kokeWM moved it off that monitor), and each window is tagged with its workspace. Only
    /// a monitor's own workspace is learned as the one it shows.
    /// </summary>
    public void Follow(Changes changes)
    {
        var world = changes.World;
        var missing = world.Outputs.Select(o => Monitor.Of(o.Identity)).Distinct()
            .Where(m => !world.Groups.Any(g => g.Id == Id(m, default)))
            .ToList();
        if (missing.Count > 0) changes.DeclareGroups([.. world.Groups, .. missing.SelectMany(Groups)]);
        foreach (var output in changes.World.Outputs)
        {
            var monitor = Monitor.Of(output.Identity);
            if (!_connected.Contains(monitor) && _shown.TryGetValue(monitor, out var shown)
                && output.ActiveGroup != shown && Cell(changes.World, shown, monitor) is not null)
                changes.ActivateGroup(output.Id, shown);
        }
        Rejoin(changes);
        Settle(changes);
        Forget(changes);
        Remember(changes.World);
        Tag(changes);
    }

    // Drops what is kept of the virtual outputs that went: none comes back, and each share makes one more. Without a
    // monitor kokeWM tells of no output, whichever virtual ones go on: nothing is known to have gone then.
    void Forget(Changes changes)
    {
        var world = changes.World;
        if (world.Outputs.Count == 0) return;
        var connected = world.Outputs.Select(o => Monitor.Of(o.Identity)).ToHashSet();
        bool stays(Monitor monitor) => !monitor.IsVirtual || connected.Contains(monitor);
        changes.DeclareGroups([.. world.Groups.Where(g => g.Output is not { } head || stays(Monitor.Of(head)))]);
        foreach (var gone in _shown.Keys.Where(m => !stays(m)).ToList()) _shown.Remove(gone);
    }

    // Puts each window back home into the workspace it had there: one without a home on the
    // monitor its tag says kokeWM moved it off (whoever placed it back, this policy or kokeWM's
    // FloatingPolicy while the host was down), into the workspace the tag says it had then.
    void Rejoin(Changes changes)
    {
        var world = changes.World;
        foreach (var window in world.Windows)
        {
            if (window.Home is not null || Monitor.On(world, window.Output) is not { } monitor
                || TagField(window.Tag, "from") != monitor.Fingerprint() || TagCell(window.Tag, "away") is not { } away)
                continue;
            var group = Id(monitor, away);
            if (group != window.Group && Cell(world, group, monitor) is not null) changes.SetGroup(window.Id, group);
        }
    }

    // Puts each window settled on another monitor than its workspace's (it has no home: the user
    // or the policy placed it there) into the workspace that monitor shows. One kokeWM moved off
    // a monitor that went keeps its workspace (and its home) wherever it is moved on the output
    // it went to, until it goes home or is moved onto another output: only then does it settle
    // (it lost its home since the last world, `_homed`). While its workspace's monitor is away, a
    // window without a home that kokeWM did not move (it hangs over onto another monitor) was not
    // placed there either: it keeps its workspace, and is in it again when that monitor comes back
    // (a virtual output does not).
    // A window with a home in the workspace of another connected monitor than its home's (taken
    // along there, that monitor went too and came back first) would be hidden where it is: it
    // settles too, and its tag keeps the workspace it goes back to.
    void Settle(Changes changes)
    {
        var world = changes.World;
        var connected = world.Outputs.Select(o => Monitor.Of(o.Identity)).ToHashSet();
        var settled = world.Windows
            .Where(w => Cell(world, w.Group) is not null)
            .Where(w => w.Home is { } home
                ? Owner(world, w.Group!.Value) is var owner && connected.Contains(owner) && owner != Monitor.Of(home.Head)
                : _homed.Contains(w.Id) || Owner(world, w.Group!.Value) is var its && (connected.Contains(its) || its.IsVirtual))
            .Select(w => (w.Id, w.Group, Monitor: Monitor.On(world, w.Output), Shown: world.Output(w.Output)?.ActiveGroup))
            .Where(w => w.Monitor is { } on && Cell(world, w.Group, on) is null && Cell(world, w.Shown, on) is not null)
            .ToList();
        foreach (var (id, _, _, shown) in settled) changes.SetGroup(id, shown!.Value);
    }

    /// <summary>
    /// Shows the workspace <paramref name="dx"/> columns and <paramref name="dy"/> rows from the one
    /// shown on the output under the pointer (else the focused window's, else the first), and
    /// focuses its front window; nothing past the edge of the grid.
    /// </summary>
    public void Switch(Changes changes, int dx, int dy)
    {
        Follow(changes);
        if (changes.World.OutputForNewWindow() is not { } output) return;
        var monitor = Monitor.Of(output.Identity);
        if (Step(Cell(changes.World, output.ActiveGroup, monitor) ?? default, dx, dy) is not { } cell) return;
        var group = Id(monitor, cell);
        changes.ActivateGroup(output.Id, group);
        var world = changes.World;
        var top = world.Stack.Select(id => world.Window(id))
            .FirstOrDefault(w => w is { Minimized: false, HiddenByPolicy: false } && w.Group == group && w.Output == output.Id);
        if (top is not null) changes.Focus(top.Id);
    }

    /// <summary>
    /// As <see cref="Switch"/> on the focused window's output, and the focused window goes along, in
    /// front; without a focused window, <see cref="Switch"/>.
    /// </summary>
    public void TakeAlong(Changes changes, int dx, int dy)
    {
        Follow(changes);
        var world = changes.World;
        if (world.Focused() is not { } focused || world.Output(focused.Output) is not { } output)
        {
            Switch(changes, dx, dy);
            return;
        }
        var monitor = Monitor.Of(output.Identity);
        if (Step(Cell(world, focused.Group, monitor) ?? Cell(world, output.ActiveGroup, monitor) ?? default, dx, dy) is not { } cell) return;
        var group = Id(monitor, cell);
        changes.SetGroup(focused.Id, group).ActivateGroup(output.Id, group).Raise(focused.Id).Focus(focused.Id);
        Tag(changes);
    }

    /// <summary>
    /// The policy let window <paramref name="id"/> be activated: its output shows its group, if that
    /// is one of the output's monitor's workspaces (kokeWM shows no monitor's group on another).
    /// </summary>
    public void Activated(Changes changes, WindowId id)
    {
        Follow(changes);
        var world = changes.World;
        if (world.Window(id) is { Group: { } group, Output: { } output }
            && Monitor.On(world, output) is { } monitor && Cell(world, group, monitor) is not null)
            changes.ActivateGroup(output, group);
    }

    /// <summary>The group of <paramref name="monitor"/>'s workspace at <paramref name="cell"/>: 32-bit FNV-1a of the monitor's fingerprint and the cell.</summary>
    public static GroupId Id(Monitor monitor, GridCell cell)
    {
        uint hash = 2166136261;
        foreach (byte b in System.Text.Encoding.UTF8.GetBytes($"{monitor.Fingerprint()}|{cell.Column},{cell.Row}"))
            hash = (hash ^ b) * 16777619;
        return new GroupId(hash);
    }

    // The groups of `monitor`, row by row.
    IEnumerable<GroupDecl> Groups(Monitor monitor) =>
        Enumerable.Range(0, rows).SelectMany(row => Enumerable.Range(0, columns).Select(column =>
        {
            var cell = new GridCell((uint)column, (uint)row);
            return new GroupDecl
            {
                Id = Id(monitor, cell),
                Name = $"{row * columns + column + 1}",
                Output = Head(monitor),
                Cell = cell,
            };
        }));

    static HeadIdentity Head(Monitor monitor) =>
        new() { Make = monitor.Make, Model = monitor.Model, Serial = monitor.Serial, Connector = monitor.Connector };

    // The cell of `group` if it is one of these workspaces' groups, and with `on`, one of that
    // monitor's.
    GridCell? Cell(World world, GroupId? group, Monitor? on = null)
    {
        if (group is not { } id || world.Groups.FirstOrDefault(g => g.Id == id) is not { Output: { } head, Cell: { } cell })
            return null;
        var monitor = Monitor.Of(head);
        if (on is { } only && only != monitor) return null;
        return OnGrid(cell) && Id(monitor, cell) == id ? cell : null;
    }

    // The monitor whose workspace `group`, one of these workspaces' groups, is.
    static Monitor Owner(World world, GroupId group) => Monitor.Of(world.Groups.First(g => g.Id == group).Output!);

    // Learns which workspace each monitor of `world` shows, which monitors are there, and which
    // windows have a home.
    void Remember(World world)
    {
        foreach (var output in world.Outputs)
        {
            var monitor = Monitor.Of(output.Identity);
            if (output.ActiveGroup is { } group && Cell(world, group, monitor) is not null) _shown[monitor] = group;
        }
        _connected = [.. world.Outputs.Select(o => Monitor.Of(o.Identity))];
        _homed = [.. world.Windows.Where(w => w.Home is not null).Select(w => w.Id)];
    }

    // Tags each window of a workspace with it (the first stage's tag); one with its home on a
    // monitor that went, with that monitor too, the workspace it had there when it went (kept from
    // the tag that names that monitor already, else its own if it is that monitor's) and the one
    // the monitor showed, if known.
    void Tag(Changes changes)
    {
        var world = changes.World;
        foreach (var window in world.Windows)
        {
            if (Cell(world, window.Group) is not { } cell) continue;
            var tag = $"ws={Text(cell)}";
            if (window.Home is { } home)
            {
                var from = Monitor.Of(home.Head);
                var away = TagField(window.Tag, "from") == from.Fingerprint()
                    ? TagCell(window.Tag, "away")
                    : Cell(world, window.Group, from);
                if (away is { } had) tag += $";away={Text(had)}";
                if (_shown.TryGetValue(from, out var group) && Cell(world, group) is { } shows) tag += $";shows={Text(shows)}";
                tag += $";from={from.Fingerprint()}";
            }
            changes.Tag(window.Id, tag);
        }
    }

    static string Text(GridCell cell) => $"{cell.Column},{cell.Row}";

    // The text of a tag's field `name` (the first stage's `name=...`), if it has one.
    static string? TagField(string tag, string name) =>
        tag.Split(';').Select(f => f.Split('=')).FirstOrDefault(f => f.Length == 2 && f[0] == name)?[1];

    // The workspace a tag of the first stage's names in its field `name` (`ws=C,R`, say), if it
    // is on the grid.
    GridCell? TagCell(string tag, string name = "ws")
    {
        if (TagField(tag, name) is not { } text) return null;
        var parts = text.Split(',');
        if (parts.Length != 2 || !uint.TryParse(parts[0], System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out uint column)
            || !uint.TryParse(parts[1], System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out uint row))
            return null;
        var cell = new GridCell(column, row);
        return OnGrid(cell) ? cell : null;
    }

    bool OnGrid(GridCell cell) => cell.Column < columns && cell.Row < rows;

    // The cell that far from `from`, if it is on the grid and not `from`.
    GridCell? Step(GridCell from, int dx, int dy)
    {
        long column = from.Column + dx, row = from.Row + dy;
        if (column < 0 || row < 0 || column >= columns || row >= rows || (dx == 0 && dy == 0)) return null;
        return new GridCell((uint)column, (uint)row);
    }
}
