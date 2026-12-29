// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// The commands a policy sends, built from the world it decides on: each one only when it
/// changes that world as the earlier ones left it (a window that has the focus is not focused
/// again, a window in front is not raised again, and so on), so that kokeWM gets the least to do.
/// A command kokeWM would refuse is not sent either: one on a window that is not in the world,
/// or the focus to a window that is minimized or hidden. Close, CancelInteractive, Spawn and a finite WarpCursor ask
/// for something to happen and are always sent, and so is SetTiled on a window in the world (the
/// world does not show the edges; kokeWM sends the client nothing when they do not change).
/// </summary>
/// <remarks>
/// <see cref="World"/> follows the commands as far as each one says: the stack (as kokeWM keeps
/// it, each dialog right in front of its parent), the focus, a window's place (and the output it
/// is on), state, minimized and hidden flags, and tag. kokeWM moves the focus off a window it
/// minimizes or hides, to a window the policy cannot tell, so the focus is none from there on (a
/// later <see cref="Focus"/> is sent whatever the window); the next world kokeWM sends shows where
/// it went.
/// </remarks>
public sealed class Changes
{
    readonly List<Command> _commands = [];

    /// <summary>No commands yet, on <paramref name="world"/>.</summary>
    public Changes(World world)
    {
        World = world;
    }

    /// <summary>The world as the commands so far leave it.</summary>
    public World World { get; private set; }

    /// <summary>The commands to send, in order.</summary>
    public IReadOnlyList<Command> Commands => _commands;

    /// <summary>
    /// Gives window <paramref name="id"/> <paramref name="rect"/>, unless it has it and keeps its
    /// home; it is then on the output it overlaps most. The outputs are the monitors: a rectangle over a virtual
    /// output (<see cref="WorldQueries.IsVirtual"/>) takes no window there (kokeWM puts it on the nearest monitor),
    /// but one that is on it stays on it while it is over it. As kokeWM keeps it, the window has no
    /// home from there on if the output it overlaps more than any other shows its home monitor (it
    /// is home) or is another output than the one it was on (moved to another screen); a place
    /// that leaves it on the output it is on, or on none (or on two equally), or takes it from
    /// none, keeps its home. A place where the window is that drops its home is sent: dropping the
    /// home changes the world (a window already home when its monitor came back).
    /// </summary>
    public Changes Place(WindowId id, Rect rect) => Place(id, rect, null);

    /// <summary>
    /// <see cref="Place(WindowId, Rect)"/> with <paramref name="transition"/> (stage 2; null: not
    /// specified).
    /// </summary>
    public Changes Place(WindowId id, Rect rect, Transition? transition)
    {
        if (Window(id) is not { } window) return this;
        bool gone = window.Home is { } home && World.SoleOutputOf(rect, window.Output) is { } on
            && (Monitor.Of(on.Identity) == Monitor.Of(home.Head) || World.SoleOutputOf(window.Rect, window.Output) is { } was && was.Id != on.Id);
        if (rect == window.Rect && !gone) return this;
        Edit(window with { Rect = rect, Output = World.OutputOf(rect, window.Output)?.Id, Home = gone ? null : window.Home });
        return Add(new Command.Place(id, rect) { Transition = transition });
    }

    /// <summary>Puts window <paramref name="id"/>'s corner at (<paramref name="x"/>, <paramref name="y"/>), at its size.</summary>
    public Changes Move(WindowId id, double x, double y) =>
        Window(id) is { } window ? Place(id, window.Rect with { X = x, Y = y }) : this;

    /// <summary>Gives window <paramref name="id"/> the focus, unless it has it or is not shown (see <see cref="Present"/>).</summary>
    public Changes Focus(WindowId id)
    {
        if (Window(id) is not { Minimized: false, HiddenByPolicy: false } || id == World.WindowFocus) return this;
        World = World with { WindowFocus = id };
        return Add(new Command.Focus(id));
    }

    /// <summary>
    /// Puts window <paramref name="id"/> in front of the others with its dialogs and its parent
    /// (kokeWM keeps a dialog right in front of its parent), unless that changes nothing.
    /// </summary>
    public Changes Raise(WindowId id) =>
        Window(id) is null ? this : Restack(Stacking.Raise(World, id), new Command.Raise(id));

    /// <summary>
    /// <see cref="Focus"/> even when the world shows window <paramref name="id"/> focused: for a
    /// handler that knows the world may be older than a focus it asked for before.
    /// </summary>
    internal Changes FocusAgain(WindowId id)
    {
        if (Window(id) is not { Minimized: false, HiddenByPolicy: false }) return this;
        World = World with { WindowFocus = id };
        return Add(new Command.Focus(id));
    }

    /// <summary>
    /// <see cref="Raise"/> even when the world shows window <paramref name="id"/> in front: for a
    /// handler that knows the world's stacking may be older than a raise it asked for before.
    /// </summary>
    internal Changes RaiseAgain(WindowId id)
    {
        if (Window(id) is null) return this;
        World = World with { Stack = Stacking.Raise(World, id) };
        return Add(new Command.Raise(id));
    }

    /// <summary>
    /// Puts window <paramref name="id"/> behind the others with its dialogs, or a dialog right in
    /// front of its parent, unless that changes nothing.
    /// </summary>
    public Changes Lower(WindowId id) =>
        Window(id) is null ? this : Restack(Stacking.Lower(World, id), new Command.Lower(id));

    /// <summary>Shows window <paramref name="id"/> if the policy hid it.</summary>
    public Changes Show(WindowId id) => SetVisible(id, true);

    /// <summary>Hides window <paramref name="id"/> (a workspace that is not shown, say), unless it is hidden.</summary>
    public Changes Hide(WindowId id) => SetVisible(id, false);

    /// <summary>Minimizes window <paramref name="id"/>, unless it is minimized.</summary>
    public Changes Minimize(WindowId id) => SetMinimized(id, true);

    /// <summary>Takes window <paramref name="id"/> out of being minimized, if it is.</summary>
    public Changes Unminimize(WindowId id) => SetMinimized(id, false);

    /// <summary>Puts window <paramref name="id"/> in <paramref name="state"/>, unless it is in it.</summary>
    public Changes SetState(WindowId id, WindowState state) => SetState(id, state, null);

    /// <summary>
    /// <see cref="SetState(WindowId, WindowState)"/> with <paramref name="transition"/> (stage 2;
    /// null: not specified).
    /// </summary>
    public Changes SetState(WindowId id, WindowState state, Transition? transition)
    {
        if (Window(id) is not { } window || window.State == state) return this;
        Edit(window with { State = state });
        return Add(new Command.SetState(id, state) { Transition = transition });
    }

    /// <summary>Puts window <paramref name="id"/> in <paramref name="state"/>, or back to normal if it is in it (out of fullscreen: to the state it had before, so a maximized window is maximized again).</summary>
    public Changes ToggleState(WindowId id, WindowState state) => ToggleState(id, state, null);

    /// <summary>
    /// <see cref="ToggleState(WindowId, WindowState)"/> with <paramref name="transition"/> either way
    /// (stage 2; null: not specified).
    /// </summary>
    public Changes ToggleState(WindowId id, WindowState state, Transition? transition) =>
        Window(id) is { } window && window.State == state
            ? SetState(id, WindowState.Normal, transition)
            : SetState(id, state, transition);

    /// <summary>
    /// Brings window <paramref name="id"/> to the user: takes it out of being minimized and
    /// hidden, raises it and gives it the focus (each as far as it is needed).
    /// </summary>
    public Changes Present(WindowId id) => Unminimize(id).Show(id).Raise(id).Focus(id);

    /// <summary>Asks window <paramref name="id"/>'s client to close it.</summary>
    public Changes Close(WindowId id) =>
        Window(id) is null ? this : Add(new Command.Close(id));

    /// <summary>Ends the move or resize of window <paramref name="id"/> that the user is making, where it is.</summary>
    public Changes CancelInteractive(WindowId id) =>
        Window(id) is null ? this : Add(new Command.CancelInteractive(id));

    /// <summary>
    /// Tells window <paramref name="id"/>'s client that it is tiled at <paramref name="edges"/>
    /// (<see cref="Command.SetTiled"/>, stage 6). With a <see cref="Place(WindowId, Rect)"/> of
    /// the window in the same changes, its client gets both in one configure.
    /// </summary>
    public Changes SetTiled(WindowId id, TiledEdges edges) =>
        Window(id) is null ? this : Add(new Command.SetTiled(id, edges));

    /// <summary>The longest tag kokeWM keeps, in bytes of UTF-8.</summary>
    public const int MaxTag = 256;

    /// <summary>
    /// Tags window <paramref name="id"/> with <paramref name="tag"/> (empty takes the tag off),
    /// unless it has it. kokeWM keeps a window's tag for the window's life and shows it in the
    /// world, across the policy's restarts, and reads nothing into it.
    /// </summary>
    /// <exception cref="ArgumentException">The tag is longer than <see cref="MaxTag"/> bytes.</exception>
    public Changes Tag(WindowId id, string tag)
    {
        if (System.Text.Encoding.UTF8.GetByteCount(tag) > MaxTag)
            throw new ArgumentException($"a tag is at most {MaxTag} bytes", nameof(tag));
        if (Window(id) is not { } window || window.Tag == tag) return this;
        Edit(window with { Tag = tag });
        return Add(new Command.SetTag(id, tag));
    }

    /// <summary>Starts program <paramref name="argv"/>[0] with the rest as its arguments.</summary>
    /// <exception cref="ArgumentException">No program is named.</exception>
    public Changes Spawn(params string[] argv)
    {
        if (argv.Length == 0 || string.IsNullOrEmpty(argv[0]))
            throw new ArgumentException("names no program", nameof(argv));
        return Add(new Command.Spawn([.. argv]));
    }

    /// <summary>Declares <paramref name="groups"/> in place of the ones before (stage 2), unless they are those.</summary>
    public Changes DeclareGroups(IReadOnlyList<GroupDecl> groups)
    {
        if (groups.SequenceEqual(World.Groups)) return this;
        World = World with { Groups = [.. groups] };
        return Add(new Command.DeclareGroups([.. groups]));
    }

    /// <summary>Puts window <paramref name="id"/> into <paramref name="group"/> (null: none; stage 2), unless it is in it.</summary>
    public Changes SetGroup(WindowId id, GroupId? group)
    {
        if (Window(id) is not { } window || window.Group == group) return this;
        Edit(window with { Group = group });
        return Add(new Command.SetGroup(id, group));
    }

    /// <summary>
    /// Output <paramref name="output"/> shows <paramref name="group"/> (stage 2), unless it shows
    /// it; <paramref name="transition"/> as <see cref="Command.ActivateGroup.Transition"/>.
    /// </summary>
    public Changes ActivateGroup(OutputId output, GroupId group, Transition? transition = null)
    {
        if (World.Output(output) is not { } on || on.ActiveGroup == group) return this;
        World = World with { Outputs = [.. World.Outputs.Select(o => o.Id == output ? o with { ActiveGroup = group } : o)] };
        if (World.Focused() is { } focused && focused.Output == output && focused.Group is { } own && own != group)
            World = World with { WindowFocus = null };
        return Add(new Command.ActivateGroup(output, group) { Transition = transition });
    }

    /// <summary>
    /// Requests a <see cref="Command.WarpCursor"/> for a finite global logical point.
    /// The observed pointer in <see cref="World"/> stays as reported by kokeWM.
    /// </summary>
    public Changes WarpCursor(Point position) =>
        double.IsFinite(position.X) && double.IsFinite(position.Y) ? Add(new Command.WarpCursor(position)) : this;

    Changes SetVisible(WindowId id, bool visible)
    {
        if (Window(id) is not { } window || window.HiddenByPolicy != visible) return this;
        Edit(window with { HiddenByPolicy = !visible });
        if (!visible) StepAside(id);
        return Add(new Command.SetVisible(id, visible));
    }

    Changes SetMinimized(WindowId id, bool minimized)
    {
        if (Window(id) is not { } window || window.Minimized == minimized) return this;
        Edit(window with { Minimized = minimized });
        if (minimized) StepAside(id);
        return Add(new Command.SetMinimized(id, minimized));
    }

    // Window `id` is no longer shown: kokeWM moves the focus off it, somewhere this cannot tell.
    void StepAside(WindowId id)
    {
        if (id == World.WindowFocus) World = World with { WindowFocus = null };
    }

    Changes Restack(List<WindowId> stack, Command command)
    {
        if (stack.SequenceEqual(World.Stack)) return this;
        World = World with { Stack = stack };
        return Add(command);
    }

    WindowInfo? Window(WindowId id) => World.Window(id);

    // The world with `changed` in place of the window of its id.
    void Edit(WindowInfo changed) =>
        World = World with { Windows = [.. World.Windows.Select(w => w.Id == changed.Id ? changed : w)] };

    /// <summary>Adds <paramref name="command"/>, which changes nothing the world shows (a decoration's).</summary>
    internal Changes Append(Command command) => Add(command);

    /// <summary>Answers <paramref name="custom"/> (stage 4): closes its mode, or chooses what its action was on.</summary>
    public Changes Answer(Event.OverviewCustom custom, Overview.OverviewAnswer answer)
    {
        ArgumentNullException.ThrowIfNull(custom);
        return Add(answer == Overview.OverviewAnswer.Choose ? custom.Choose() : custom.Close());
    }

    Changes Add(Command command)
    {
        _commands.Add(command);
        return this;
    }
}
