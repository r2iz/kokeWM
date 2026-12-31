// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Simulations;
using Shader = Koke.Policy.Sdk.Shaders.Shader;
using ShaderException = Koke.Policy.Sdk.Shaders.ShaderException;
using ShaderSet = Koke.Policy.Sdk.Shaders.ShaderSet;

namespace Koke.Policy.Sdk;

/// <summary>
/// Builds a policy by method chaining: how new windows start (a placement and window rules),
/// what keys do (bindings), who may activate a window, workspaces, how kokeWM animates and snaps
/// (stage 2 of the contract), what a taskbar may do, how windows are decorated and which cursors
/// kokeWM draws (stage 3), its effects and what windows do while they move with kokeWM's default
/// package (stage 4), whether the focus follows the mouse (stage 5), what it
/// shows for a moment (stage 8), and what the policy does on kokeWM's events. Every callback and
/// event handler adds its commands to a <see cref="Changes"/>, so that only the commands that
/// change the world are sent. A builder made with the host's <see cref="PolicyContext"/> builds
/// for the stage of the contract kokeWM chose (its workspaces are kokeWM's groups from stage 2);
/// what the stage does not have is not sent (the host warns of it once).
/// </summary>
/// <example>
/// <code>
/// IPolicy policy = new PolicyBuilder()
///     .Rule(w => w.AppId == "mpv", r => r.Fullscreen().NoFocus())
///     .CycleWindows("Alt+Tab", "Alt+Shift+Tab", includeHidden: false)
///     .Bind("Mod+Q", FocusedWindow.Close())
///     .Bind("Mod+Return", c => c.Spawn("foot"))
///     .Workspaces(columns: 4, rows: 3, switchWith: "Ctrl+Mod", takeWith: "Ctrl+Shift+Mod")
///     .Build();
/// </code>
/// </example>
public sealed class PolicyBuilder
{
    readonly PolicyContext _context;
    readonly WindowRules _rules = new();
    readonly KeyBindings _bindings = new();
    readonly Dictionary<Type, List<Action<Changes, Event>>> _handlers = [];
    // What learns from the world kokeWM sent before every decision and event (the workspaces of
    // windows tagged before the policy started).
    readonly List<Action<World>> _preparers = [];
    // What follows every decision and event, after the callbacks and handlers.
    readonly List<Action<Changes>> _followers = [];
    // What follows an activation the policy allows, of the window it names.
    readonly List<Action<Changes, WindowId>> _activated = [];
    Func<World, Request.Activate, bool> _activation = Activation.FromFocused;
    Func<World, Request.ActivateGroup, bool> _groupSwitch = (_, _) => true;
    Func<World, Request.Toplevel, bool> _toplevel = (_, _) => true;
    // What a session opens with besides the bindings, from the world kokeWM sent with its welcome.
    readonly List<Func<World, IReadOnlyList<Command>>> _openers = [];
    readonly List<AnimationRule> _animationRules = [];
    IReadOnlyList<SnapZone>? _snapZones;
    Transition? _open;
    bool _workspaces;
    bool _decorated;
    bool _focusFollowsMouse;
    // The window cycles of CycleWindows, which the focus that follows the mouse waits for.
    readonly List<WindowCycle> _cycles = [];
    bool _cursors;
    uint _overlays;
    bool _effects;
    // The effects declared on a connection of stage 4 (the policy's, then the default package's
    // at Build), opened where the policy gave them among its declarations.
    EffectSet? _effectSet;
    bool _effectsOpen;
    // The simulation rules of a connection of stage 4 (the policy's, then the default package's
    // at Build), declared with the simulations they name after the effects.
    readonly List<SimulationRule> _simulationRules = [];
    bool _simulations;
    // The overview modes of a connection of stage 4, declared after the simulations.
    readonly List<Overview.OverviewMode> _overviewModes = [];
    bool _overviews;
    readonly List<Shader> _shaders = [];
    bool _withoutDefaultPackage;
    bool _built;

    /// <summary>A builder for the first stage of the contract (a policy built without the host's context).</summary>
    public PolicyBuilder()
        : this(new PolicyContext())
    {
    }

    /// <summary>A builder for the stage of the contract <paramref name="context"/> says kokeWM chose.</summary>
    public PolicyBuilder(PolicyContext context)
    {
        _context = context;
    }

    /// <summary>
    /// Places new windows by <paramref name="placement"/> where no rule's placement applies, and
    /// at the origin where it does not apply either. By default, a dialog goes over the middle of
    /// its parent and other windows cascade (FloatingPolicy's way).
    /// </summary>
    public PolicyBuilder Place(Placement placement)
    {
        Mutable()._rules.Placement = placement;
        return this;
    }

    /// <summary>
    /// Adds a window rule: the new windows that <paramref name="match"/> holds for start as
    /// <paramref name="effects"/> says. Every matching rule applies, in the order they were
    /// added, a later one over what an earlier one set; what no rule sets is the default: the
    /// policy's placement, the client's size and requested state, the focus, the client's own
    /// decorations.
    /// </summary>
    public PolicyBuilder Rule(Func<NewWindow, bool> match, Action<WindowRule> effects)
    {
        var rule = new WindowRule();
        effects(rule);
        Mutable()._rules.Add(match, rule);
        return this;
    }

    /// <summary>
    /// Binds <paramref name="keys"/> (kokeWM's spec: <c>Mod+Shift+Q</c>, with <c>Mod</c> the
    /// configured modifier) to <paramref name="onFocused"/>, which kokeWM runs on the focused
    /// window without asking the policy (see <see cref="FocusedWindow"/>). With
    /// <paramref name="flags"/>, kokeWM repeats it while the keys are held
    /// (<see cref="BindingFlags.Repeat"/>), or runs it while the screen is locked
    /// (<see cref="BindingFlags.WhenLocked"/>) or a client inhibits the shortcuts
    /// (<see cref="BindingFlags.WhenInhibited"/>); by default, none of these.
    /// </summary>
    /// <exception cref="ArgumentException">The keys are blank or bound already.</exception>
    /// <exception cref="ArgumentNullException">No action is given.</exception>
    public PolicyBuilder Bind(string keys, WindowAction onFocused, BindingFlags? flags = null)
    {
        Mutable()._bindings.Bind(keys, onFocused, flags);
        return this;
    }

    /// <summary>
    /// Binds <paramref name="keys"/> to <paramref name="callback"/>, which kokeWM asks the policy
    /// to run (the input waits for the answer, 50 ms at most); <paramref name="flags"/> as for the
    /// other <see cref="Bind(string, WindowAction, BindingFlags?)"/>.
    /// </summary>
    /// <exception cref="ArgumentException">The keys are blank or bound already.</exception>
    public PolicyBuilder Bind(string keys, Action<Changes> callback, BindingFlags? flags = null)
    {
        Mutable()._bindings.Bind(keys, callback, flags);
        return this;
    }

    /// <summary>
    /// Binds <paramref name="forward"/> and <paramref name="backward"/> to the window cycle
    /// (FloatingPolicy's Alt+Tab): while the modifiers are held, the keys visit the windows front
    /// to back and back, minimized ones too, and those the policy hid unless
    /// <paramref name="includeHidden"/> is false (a policy with <see cref="Workspaces"/> leaves
    /// out the windows of the workspaces not shown), each shown, raised and focused while the
    /// cycle is on it; releasing the modifiers keeps the window it is on. Holding a key goes on
    /// (kokeWM repeats it).
    /// </summary>
    /// <exception cref="ArgumentException">The keys are blank or bound already.</exception>
    public PolicyBuilder CycleWindows(string forward, string backward, bool includeHidden = true)
    {
        var cycle = new WindowCycle(includeHidden);
        var repeat = new BindingFlags { Repeat = true };
        Bind(forward, c => cycle.Step(c, forward: true), repeat)
            .Bind(backward, c => cycle.Step(c, forward: false), repeat)
            .OnModifiersReleased(_ => cycle.End())
            .OnWindowUnmapped((_, id) => cycle.Forget(id));
        _cycles.Add(cycle);
        return this;
    }

    /// <summary>
    /// Gives every monitor a grid of <paramref name="columns"/> × <paramref name="rows"/>
    /// workspaces (Wayfire's), one shown at a time; the windows of the others are hidden (kokeWM
    /// knows of no workspace). <paramref name="switchWith"/> and an arrow key (<c>Ctrl+Mod</c> and
    /// <c>Left</c>, say) show the next workspace that way on the output under the pointer (else
    /// the focused window's) and focus its front window; <paramref name="takeWith"/> and an arrow
    /// do so on the focused window's output and take the window along, in front. Nothing goes past
    /// the edge of the grid. A new window goes on the workspace its output shows, and so does a
    /// window the user moves onto another output; one that kokeWM moves off a monitor that went
    /// keeps its place on that monitor's grid while it is moved, snapped, maximized or taken to
    /// another workspace on the output it went to (kokeWM keeps its home), and goes back onto that
    /// workspace when it is placed home (with <see cref="ReturnWindowsHome"/>, when the monitor
    /// comes back), which shows the workspace it showed: the windows of the workspaces it did not
    /// show are hidden again. One the user moves onto another output while the monitor is away
    /// (its home goes) joins the workspace shown there and stays. An activation the policy allows
    /// shows the workspace of the window, if the window's output may show it (an output shows only
    /// its own monitor's workspaces).
    /// <para>
    /// Each window's workspace is kept in its tag (<see cref="Changes.Tag"/>), which kokeWM keeps
    /// for the policy: a policy that starts again (its process restarted) finds the workspaces of
    /// the windows there, and shows on each output the workspace of its front window that is
    /// shown, or else the first workspace without windows (nothing on the screen changes). A
    /// window without such a tag (hidden by another policy) goes on the workspace shown. The tag
    /// of a window kokeWM moved off a monitor that went also keeps the workspace it had there and
    /// the one that monitor showed, so that both come back after such a restart too.
    /// </para>
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">The grid has no column or no row.</exception>
    /// <exception cref="ArgumentException">The modifiers are blank or the same, or a key is bound already.</exception>
    /// <exception cref="InvalidOperationException">The policy has workspaces already.</exception>
    public PolicyBuilder Workspaces(int columns, int rows, string switchWith, string takeWith)
    {
        if (Mutable()._workspaces) throw new InvalidOperationException("the policy has workspaces already");
        ArgumentOutOfRangeException.ThrowIfLessThan(columns, 1);
        ArgumentOutOfRangeException.ThrowIfLessThan(rows, 1);
        string switching = switchWith.Trim(), taking = takeWith.Trim();
        if (switching.Length == 0 || taking.Length == 0)
            throw new ArgumentException("no modifiers go with the arrow keys");
        if (switching == taking) throw new ArgumentException($"{switching} both switches and takes along");
        (string Key, int Dx, int Dy)[] arrows = [("Left", -1, 0), ("Right", 1, 0), ("Up", 0, -1), ("Down", 0, 1)];
        if (_context.ProtocolVersion >= 2)
        {
            var groups = new GroupWorkspaces(columns, rows);
            foreach (var (key, dx, dy) in arrows) Bind($"{switching}+{key}", c => groups.Switch(c, dx, dy));
            foreach (var (key, dx, dy) in arrows) Bind($"{taking}+{key}", c => groups.TakeAlong(c, dx, dy));
            _openers.Add(groups.Opening);
            _followers.Add(groups.Follow);
            _activated.Add(groups.Activated);
            _workspaces = true;
            return this;
        }
        var workspaces = new Workspaces(columns, rows);
        foreach (var (key, dx, dy) in arrows) Bind($"{switching}+{key}", c => workspaces.Switch(c, dx, dy));
        foreach (var (key, dx, dy) in arrows) Bind($"{taking}+{key}", c => workspaces.TakeAlong(c, dx, dy));
        _preparers.Add(workspaces.Recall);
        _followers.Add(workspaces.Follow);
        _activated.Add(workspaces.Activated);
        _workspaces = true;
        return this;
    }

    /// <summary>
    /// Wayfire's grid (<see cref="Sdk.Grid"/>): <paramref name="modifier"/> with the arrow keys (Up
    /// maximizes, Down restores, Left and Right take the halves) and with the keypad's digits (by
    /// their keycodes, whatever Num Lock says: 1–9 the slots as the keypad lays them out, 0
    /// restores) put the focused window into its slot with <paramref name="transition"/> (stage 2;
    /// null: not specified). Callbacks in that order: Up, Down, Left, Right, then the keypad's 7, 8,
    /// 9, 4, 5, 6, 1, 2, 3, 0.
    /// </summary>
    /// <exception cref="ArgumentException">The modifiers are blank, or a key is bound already.</exception>
    public PolicyBuilder Grid(string modifier, Transition? transition)
    {
        string with = modifier.Trim();
        if (with.Length == 0) throw new ArgumentException("no modifiers go with the grid's keys");
        var grid = new global::Koke.Policy.Sdk.Grid(transition);
        Bind($"{with}+Up", c => grid.Put(c, GridSlot.Center));
        Bind($"{with}+Down", grid.Restore);
        Bind($"{with}+Left", c => grid.Put(c, GridSlot.Left));
        Bind($"{with}+Right", c => grid.Put(c, GridSlot.Right));
        // The keypad's keys by their XKB keycodes (the kernel's KEY_KP* + 8), top row first.
        (uint Code, GridSlot? Slot)[] keypad =
        [
            (79, GridSlot.TopLeft), (80, GridSlot.Top), (81, GridSlot.TopRight),
            (83, GridSlot.Left), (84, GridSlot.Center), (85, GridSlot.Right),
            (87, GridSlot.BottomLeft), (88, GridSlot.Bottom), (89, GridSlot.BottomRight),
            (90, null),
        ];
        foreach (var (code, slot) in keypad)
        {
            if (slot is { } s) Bind($"{with}+code:{code}", c => grid.Put(c, s));
            else Bind($"{with}+code:{code}", grid.Restore);
        }
        return OnWindowUnmapped((_, id) => grid.Forget(id));
    }

    /// <summary>New windows open with <paramref name="transition"/> (stage 2; <see cref="Reply.Manage.Open"/>).</summary>
    public PolicyBuilder OpenWith(Transition transition)
    {
        Mutable()._open = transition;
        return this;
    }

    /// <summary>
    /// kokeWM animates what <paramref name="trigger"/> says with <paramref name="transition"/>, for
    /// the windows <paramref name="match"/> holds for (null: every window), unless an earlier rule
    /// matches (stage 2; <see cref="Command.SetAnimationRules"/>).
    /// </summary>
    public PolicyBuilder Animate(AnimationTrigger trigger, Transition transition, WindowMatch? match = null)
    {
        Mutable()._animationRules.Add(new AnimationRule(trigger, transition) { Match = match });
        return this;
    }

    /// <summary>A move's drop snaps a window in <paramref name="zones"/> (stage 2; none: no snapping; see <see cref="SnapZone.Wayfire"/>).</summary>
    public PolicyBuilder SnapZones(IEnumerable<SnapZone> zones)
    {
        Mutable()._snapZones = [.. zones];
        return this;
    }

    /// <summary>Allows an output's switch to a group kokeWM asks about when <paramref name="rule"/> says so (stage 2; by default, every one).</summary>
    public PolicyBuilder AllowGroupSwitch(Func<World, Request.ActivateGroup, bool> rule)
    {
        Mutable()._groupSwitch = rule;
        return this;
    }

    /// <summary>
    /// Allows a taskbar's request when <paramref name="rule"/> says so (stage 3; by default, every
    /// one). An activation it allows shows the workspace of the window, as one a client asked for;
    /// so does a restore of a minimized window it allows, which kokeWM finishes as an activate (a rule
    /// that keeps taskbars from focusing windows refuses that restore too).
    /// </summary>
    public PolicyBuilder AllowToplevel(Func<World, Request.Toplevel, bool> rule)
    {
        Mutable()._toplevel = rule;
        return this;
    }

    /// <summary>
    /// When a monitor comes back, places the windows kokeWM moved off it back where they were
    /// (FloatingPolicy does), wherever they were moved meanwhile on the output they went to; one
    /// the user moved onto another output stays (its home went). A window keeps its size mode, and
    /// goes where kokeWM's <see cref="WindowInfo.Home"/> says: on the monitor as it is now, at that
    /// mode. With <see cref="Workspaces"/>, in either order, each goes back into its workspace
    /// there too.
    /// </summary>
    public PolicyBuilder ReturnWindowsHome() => OnOutputsChanged(Homes.Return);

    /// <summary>
    /// Decorates the server-side-decorated windows with <paramref name="decorations"/> (stage 3):
    /// a window takes the first whose match holds for it, else kokeWM's default. Each is declared
    /// as a slot of its own when a session or generation opens (a hot reload declares them whole
    /// again); the SDK answers kokeWM's rebuilds, runs the nodes' click callbacks, sends the
    /// changes of their bindables, and sends their images. Before stage 3 nothing is declared (the
    /// log says so once).
    /// </summary>
    /// <exception cref="ArgumentException">No decoration is given, or more than 64.</exception>
    /// <exception cref="InvalidOperationException">The policy decorates already (its decorations are one ordered list, given at once).</exception>
    public PolicyBuilder Decorate(params DecorationComponent[] decorations)
    {
        ArgumentNullException.ThrowIfNull(decorations);
        if (decorations.Length is 0 or > 64) throw new ArgumentException("a policy declares 1 to 64 decorations", nameof(decorations));
        Mutable();
        if (_decorated) throw new InvalidOperationException("a policy decorates once: give every decoration to one Decorate, in the order a window takes the first that matches");
        _decorated = true;
        if (_context.ProtocolVersion < 3)
        {
            _context.Log.WriteLine(
                $"the policy's decorations need stage 3 of the contract; kokeWM chose stage {_context.ProtocolVersion}: they are not declared");
            return this;
        }
        var set = new DecorationSet(_context, decorations);
        _openers.Add(set.Open);
        foreach (var kind in DecorationSet.Heard)
        {
            if (!_handlers.TryGetValue(kind, out var list)) _handlers[kind] = list = [];
            list.Add(set.Handle);
        }
        _followers.Add(set.Flush);
        return this;
    }

    /// <summary>
    /// Declares <paramref name="cursors"/>, which kokeWM draws (stage 3): where several apply, a
    /// decoration node's hover (the node nearest the pointer first) over windows over everywhere,
    /// and among those of one rank the first given. They are declared when a session or
    /// generation opens (a hot reload declares them again; their images are sent once a
    /// connection), and the plain cursor shows where none applies. Before stage 3 nothing is declared (the log says so once).
    /// </summary>
    /// <exception cref="ArgumentException">No cursor is given, or more than 64 (kokeWM takes 64).</exception>
    /// <exception cref="InvalidOperationException">The policy declares cursors already (they are one ordered list, given at once).</exception>
    /// <exception cref="DecorationException">A cursor replaces the plain cursor with a tree kokeWM draws nothing of (texts, icons, shadows or gradients alone), or a cursor at rest (not <see cref="Cursor.Live"/>) reads an angle.</exception>
    public PolicyBuilder Cursors(params Cursor[] cursors)
    {
        ArgumentNullException.ThrowIfNull(cursors);
        if (cursors.Length is 0 or > 64) throw new ArgumentException("a policy declares 1 to 64 cursors", nameof(cursors));
        foreach (var cursor in cursors) ArgumentNullException.ThrowIfNull(cursor, nameof(cursors));
        foreach (var cursor in cursors) cursor.ValidateForDeclaration();
        Mutable();
        if (_cursors) throw new InvalidOperationException("a policy declares its cursors once: give every cursor to one Cursors, in the order kokeWM takes the first of a scope");
        _cursors = true;
        if (_context.ProtocolVersion < 3)
        {
            _context.Log.WriteLine(
                $"the policy's cursors need stage 3 of the contract; kokeWM chose stage {_context.ProtocolVersion}: they are not declared");
            return this;
        }
        var set = new CursorSet(_context, [.. cursors]);
        _openers.Add(set.Open);
        foreach (var kind in CursorSet.Heard)
        {
            if (!_handlers.TryGetValue(kind, out var list)) _handlers[kind] = list = [];
            list.Add(set.Handle);
        }
        return this;
    }

    /// <summary>
    /// Gives the policy a place to show an overlay in for a moment, <paramref name="slot"/>, which
    /// its callbacks and handlers show it with (stage 8): at most 4 a policy, those shown last in
    /// front. Before stage 8 it shows nothing (the log says so once).
    /// </summary>
    /// <example>
    /// <code>
    /// new PolicyBuilder(context)
    ///     .Overlay(out var volume)
    ///     .OnMessage("volume", (changes, body) =&gt; volume.Show(changes, VolumeOverlay(body)))
    /// </code>
    /// </example>
    /// <exception cref="InvalidOperationException">The policy has 4 already (kokeWM shows no more at once).</exception>
    public PolicyBuilder Overlay(out OverlaySlot slot)
    {
        Mutable();
        if (_overlays == MaxOverlays) throw new InvalidOperationException($"a policy has at most {MaxOverlays} overlays: show another in one of them");
        slot = new OverlaySlot(_context, new OverlayId(++_overlays));
        if (!slot.Supported)
        {
            if (_overlays == 1)
                _context.Log.WriteLine(
                    $"the policy's overlays need stage 8 of the contract; kokeWM chose stage {_context.ProtocolVersion}: they are not shown");
            return this;
        }
        foreach (var kind in OverlaySlot.Heard)
        {
            if (!_handlers.TryGetValue(kind, out var list)) _handlers[kind] = list = [];
            list.Add(slot.Handle);
        }
        return this;
    }

    // The overlays kokeWM shows at once.
    const uint MaxOverlays = 4;

    /// <summary>
    /// Declares <paramref name="effects"/>, which kokeWM runs on its own (stage 4), ids 1 on in
    /// their order: a transition names one by its id (<see cref="Transition.UserEffect"/>), and an
    /// effect's <see cref="WindowEffect.Fallback"/> is one of them. Each is recorded here (its
    /// Build run in a symbolic context: m7-plan 4.2) and declared when a session or generation
    /// opens; kokeWM's refusals are logged. Before stage 4 nothing is recorded or declared (the
    /// log says so once).
    /// </summary>
    /// <exception cref="ArgumentException">No effect is given, more than 64, one twice, or one falls back on itself or on one not given.</exception>
    /// <exception cref="InvalidOperationException">The policy declares effects already (they are one list, given at once).</exception>
    /// <exception cref="EffectException">An effect's Build cannot be recorded, or the effect is past a cap of the contract.</exception>
    public PolicyBuilder Effects(params WindowEffect[] effects)
    {
        ArgumentNullException.ThrowIfNull(effects);
        if (effects.Length is 0 or > EffectSet.MaxEffects)
            throw new ArgumentException($"a policy declares 1 to {EffectSet.MaxEffects} effects", nameof(effects));
        foreach (var effect in effects) ArgumentNullException.ThrowIfNull(effect, nameof(effects));
        if (effects.Distinct(ReferenceEqualityComparer.Instance).Count() != effects.Length)
            throw new ArgumentException("an effect is given twice", nameof(effects));
        Mutable();
        if (_effects) throw new InvalidOperationException("a policy declares its effects once: give every effect to one Effects, in the order of their ids");
        _effects = true;
        if (_context.ProtocolVersion < 4)
        {
            _context.Log.WriteLine(
                $"the policy's effects need stage 4 of the contract; kokeWM chose stage {_context.ProtocolVersion}: they are not declared");
            return this;
        }
        _effectSet = new EffectSet(_context, effects);
        OpenEffects();
        return this;
    }

    /// <summary>
    /// Says what windows do while they are moved or resized (stage 4): the first of
    /// <paramref name="rules"/> that matches a window runs a simulation, a continuing effect of the
    /// policy's (<see cref="Effects"/>, of the kind <see cref="EffectKinds.Move"/>) or nothing. The
    /// simulations they name are declared (ids 1 on, in the order the rules first name them, each
    /// checked against the contract's caps: <see cref="SimulationDeclaration.Of"/>), then the rules,
    /// when a session or generation opens, after the effects; kokeWM's refusals are logged. On a
    /// connection of stage 4 the default package's rules (the wobbly windows) follow the policy's,
    /// but for those of a simulation the policy's rules name themselves, unless the policy says
    /// <see cref="WithoutDefaultPackage"/>. Before stage 4 nothing is declared (the log says so once).
    /// </summary>
    /// <exception cref="ArgumentException">No rule is given, more than 256, or they name more than 8 simulations.</exception>
    /// <exception cref="InvalidOperationException">The policy gives its simulation rules already (they are one ordered list, given at once).</exception>
    public PolicyBuilder SimulationRules(params SimulationRule[] rules)
    {
        ArgumentNullException.ThrowIfNull(rules);
        if (rules.Length is 0 or > SimulationSet.MaxRules)
            throw new ArgumentException($"a policy gives 1 to {SimulationSet.MaxRules} simulation rules", nameof(rules));
        foreach (var rule in rules) ArgumentNullException.ThrowIfNull(rule, nameof(rules));
        int named = rules.Select(r => r.Simulation).OfType<WindowSimulation>().Distinct(ReferenceEqualityComparer.Instance).Count();
        if (named > SimulationSet.MaxSimulations)
            throw new ArgumentException($"the rules name {named} simulations; kokeWM takes {SimulationSet.MaxSimulations}", nameof(rules));
        Mutable();
        if (_simulations) throw new InvalidOperationException("a policy gives its simulation rules once: give every rule to one SimulationRules, in the order kokeWM tries them");
        _simulations = true;
        if (_context.ProtocolVersion < 4)
        {
            _context.Log.WriteLine(
                $"the policy's simulation rules need stage 4 of the contract; kokeWM chose stage {_context.ProtocolVersion}: they are not declared");
            return this;
        }
        _simulationRules.AddRange(rules);
        return this;
    }

    /// <summary>
    /// Declares <paramref name="modes"/>, overview modes kokeWM runs on its own (stage 4; ADR-032
    /// decision 15), ids 1 on in their order (<see cref="Overview.OverviewModeId"/>; a request from
    /// one names it, <see cref="Request.Activate.Mode"/>, and so does a Custom action's event,
    /// <see cref="Event.OverviewCustom"/>). Each is checked against the contract's caps
    /// (<see cref="Overview.OverviewDeclaration.Of"/>) when the policy is built and declared when a
    /// session or generation opens, after the effects and simulations; kokeWM's refusals are
    /// logged. On a connection of stage 4 the default package's modes follow the policy's (ids after
    /// theirs), but for those of a frame type the policy's modes have themselves, unless the policy
    /// says <see cref="WithoutDefaultPackage"/>. Before stage 4 nothing is declared (the log says so
    /// once).
    /// </summary>
    /// <exception cref="ArgumentException">No mode is given, more than 16, or one twice.</exception>
    /// <exception cref="InvalidOperationException">The policy declares its modes already (they are one list, given at once).</exception>
    public PolicyBuilder OverviewModes(params Overview.OverviewMode[] modes)
    {
        ArgumentNullException.ThrowIfNull(modes);
        if (modes.Length is 0 or > Overview.OverviewSet.MaxModes)
            throw new ArgumentException($"a policy declares 1 to {Overview.OverviewSet.MaxModes} overview modes", nameof(modes));
        foreach (var mode in modes) ArgumentNullException.ThrowIfNull(mode, nameof(modes));
        if (modes.Distinct(ReferenceEqualityComparer.Instance).Count() != modes.Length)
            throw new ArgumentException("an overview mode is given twice", nameof(modes));
        Mutable();
        if (_overviews) throw new InvalidOperationException("a policy declares its overview modes once: give every mode to one OverviewModes, in the order of their ids");
        _overviews = true;
        if (_context.ProtocolVersion < 4)
        {
            _context.Log.WriteLine(
                $"the policy's overview modes need stage 4 of the contract; kokeWM chose stage {_context.ProtocolVersion}: they are not declared");
            return this;
        }
        _overviewModes.AddRange(modes);
        return this;
    }

    /// <summary>
    /// Declares <paramref name="shaders"/> (stage 4): each is sent to kokeWM when a session or
    /// generation opens, before the declarations that name it. The shaders the
    /// policy's effects draw with (<see cref="Effects.WindowEffect.Shader"/>) are declared with them,
    /// and those its decorations' fills draw with (<see cref="Shaders.Shader.Fill"/> in a
    /// <c>Build</c>) with the declarations that name them, without being given here. kokeWM's refusals are logged (<see cref="OnShaderRejected"/> hears its checks'). Before
    /// stage 4 nothing is sent (the log says so once).
    /// </summary>
    /// <exception cref="ArgumentException">No shader is given.</exception>
    public PolicyBuilder Shaders(params Shader[] shaders)
    {
        ArgumentNullException.ThrowIfNull(shaders);
        if (shaders.Length == 0) throw new ArgumentException("a policy declares one shader or more", nameof(shaders));
        foreach (var shader in shaders) ArgumentNullException.ThrowIfNull(shader, nameof(shaders));
        Mutable()._shaders.AddRange(shaders);
        return this;
    }

    /// <summary>
    /// Runs <paramref name="handler"/> when kokeWM's checks refuse one of the policy's shaders
    /// (stage 4; <see cref="Event.ShaderRejected"/>): the effects that name it run their fallback.
    /// </summary>
    public PolicyBuilder OnShaderRejected(Action<Changes, Event.ShaderRejected> handler) => On(handler);

    /// <summary>
    /// Runs <paramref name="handler"/> on each of kokeWM's notices of the window under the pointer
    /// (stage 5; <see cref="Event.PointerHover"/>): when it is another, and when kokeWM tells it
    /// again. <see cref="FocusFollowsMouse"/> is one such handler.
    /// </summary>
    public PolicyBuilder OnPointerHover(Action<Changes, Event.PointerHover> handler) => On(handler);

    /// <summary>
    /// Gives the focus to the window the pointer moves onto (stage 5), as Sway's
    /// <c>focus_follows_mouse</c>: in <see cref="FocusFollowsMouseMode.Yes"/> when the pointer moves
    /// onto another window, in <see cref="FocusFollowsMouseMode.Always"/> also when it moves within a
    /// window that does not have the focus (once after each change of the focus). A window that
    /// comes under a still pointer (one raised, hidden or closed, a workspace switched) or under the
    /// pointer when a hold ends (a button let go) does not take the focus then (in Always, at the
    /// next motion within it), and neither does one that has it or is not shown, nor any while the
    /// window cycle of <see cref="CycleWindows"/> goes. With <paramref name="raise"/>, the window
    /// is raised before it is focused. kokeWM does not wait for the policy: keys typed before its
    /// answer go where the focus was. The world the handler is told may be older than its
    /// answers, so it keeps the window it last asked to focus for as long as the policy runs: once
    /// it has asked, the window the pointer moves onto is focused (and raised) even when the world
    /// shows it focused (or in front), unless it is the window asked for last. So after a focus
    /// the handler did not ask for (a key, a closed window, a workspace switch), the next motion
    /// onto the focused window focuses (and raises) it once more. A new generation of the policy
    /// starts with nothing asked (a focus the old one asked for may still land after the switch,
    /// once). Before stage 5 the focus follows clicks alone (the log says so
    /// once).
    /// </summary>
    /// <exception cref="InvalidOperationException">The focus follows the mouse already (give one FocusFollowsMouse).</exception>
    public PolicyBuilder FocusFollowsMouse(FocusFollowsMouseMode mode, bool raise = false)
    {
        Mutable();
        if (_focusFollowsMouse) throw new InvalidOperationException("a policy's focus follows the mouse one way: give one FocusFollowsMouse");
        _focusFollowsMouse = true;
        if (_context.ProtocolVersion < 5)
        {
            _context.Log.WriteLine(
                $"the policy's focus follows the mouse needs stage 5 of the contract; kokeWM chose stage {_context.ProtocolVersion}: the focus follows clicks");
            return this;
        }
        var cycles = _cycles;
        // The window this handler last asked to focus, for the whole generation: no world tells
        // whether it is older than an answer, so one that shows this focus proves nothing about
        // a later one, nor about the stacking.
        WindowId? asked = null;
        return OnPointerHover((changes, hover) =>
        {
            var world = changes.World;
            if (HoverFocus.Target(mode, hover, world, cycling: cycles.Exists(c => c.Going)) is not { } window) return;
            if (window == world.WindowFocus && (asked is null || asked == window)) return;
            if (asked is null)
            {
                if (raise) changes.Raise(window);
                changes.Focus(window);
            }
            else
            {
                if (raise) changes.RaiseAgain(window);
                changes.FocusAgain(window);
            }
            asked = window;
        });
    }

    /// <summary>
    /// Runs <paramref name="handler"/> on each Custom action of the policy's open overview modes
    /// (stage 4): it answers with <see cref="Changes.Answer"/> (or leaves the mode open).
    /// </summary>
    public PolicyBuilder OnOverviewCustom(Action<Changes, Event.OverviewCustom> handler) => On(handler);

    // From stage 4: the default package's modes after the policy's (unless it opted out), but for
    // those of a frame type the policy's modes have themselves; then the modes open each session
    // and generation, after the simulations.
    void DeclareOverviews()
    {
        if (_context.ProtocolVersion < 4) return;
        if (!_withoutDefaultPackage && _context.DefaultPackage is { } package)
        {
            var given = _overviewModes.Select(m => m.Frame.GetType()).ToHashSet();
            var more = package.OverviewModes().Where(m => !given.Contains(m.Frame.GetType())).ToList();
            if (_overviewModes.Count + more.Count > Overview.OverviewSet.MaxModes)
                throw new Overview.OverviewException(
                    $"the policy declares {_overviewModes.Count} overview modes, and kokeWM's default package adds {more.Count}: {_overviewModes.Count + more.Count} are past the contract's {Overview.OverviewSet.MaxModes}; declare at most {Overview.OverviewSet.MaxModes - more.Count} modes, or call WithoutDefaultPackage()");
            _overviewModes.AddRange(more);
        }
        if (_overviewModes.Count == 0) return;
        var set = new Overview.OverviewSet(_context, _overviewModes);
        _openers.Add(set.Open);
        foreach (var kind in Overview.OverviewSet.Heard)
        {
            if (!_handlers.TryGetValue(kind, out var list)) _handlers[kind] = list = [];
            list.Add(set.Handle);
        }
    }

    /// <summary>
    /// Declares none of kokeWM's default package (stage 4). By default a builder declares the
    /// default package's effects (<see cref="PolicyContext.DefaultPackage"/>) on a connection of
    /// stage 4 after the policy's own (<see cref="Effects"/>), but for those the policy gives itself
    /// (m7-plan 12.16), its simulation rules after the policy's (<see cref="SimulationRules"/>), and
    /// its overview modes after the policy's (<see cref="OverviewModes"/>).
    /// Without them, kokeWM keeps no default tier of the policy's for when no policy runs, and
    /// warns of it once.
    /// </summary>
    public PolicyBuilder WithoutDefaultPackage()
    {
        Mutable()._withoutDefaultPackage = true;
        return this;
    }

    // The effects open each session and generation, in the place of the first that declared some
    // (Effects, else Build), and their refusals are logged.
    void OpenEffects()
    {
        if (_effectsOpen) return;
        _effectsOpen = true;
        _openers.Add(world => _effectSet!.Open(world));
        foreach (var kind in EffectSet.Heard)
        {
            if (!_handlers.TryGetValue(kind, out var list)) _handlers[kind] = list = [];
            list.Add((changes, e) => _effectSet!.Handle(changes, e));
        }
    }

    // From stage 4, unless the policy opted out: the default package's effects after the
    // policy's, each standing for a built-in none of the policy's default package's effects
    // stands for (a policy that gives some of them itself, to name them by its own ids, keeps
    // those). Only WithoutDefaultPackage() leaves them out: past the contract's 64 together, the
    // policy does not build (CX6-1).
    void DeclareDefaultPackage()
    {
        if (_context.ProtocolVersion < 4 || _withoutDefaultPackage || _context.DefaultPackage is not { } package) return;
        var given = (_effectSet?.Effects ?? []).Where(e => e.DefaultPackage).Select(e => e.StandsFor).ToHashSet();
        var more = package.Effects().Where(e => !given.Contains(e.StandsFor)).ToList();
        if (more.Count == 0) return;
        int count = (_effectSet?.Effects.Count ?? 0) + more.Count;
        if (count > EffectSet.MaxEffects)
            throw new EffectException(
                $"the policy declares {count - more.Count} effects, and kokeWM's default package adds {more.Count}: {count} are past the contract's {EffectSet.MaxEffects}; declare at most {EffectSet.MaxEffects - more.Count} effects, or call WithoutDefaultPackage()");
        _effectSet = _effectSet?.Adding(more) ?? new EffectSet(_context, more);
        OpenEffects();
    }

    // From stage 4, after the effects are final: the default package's simulation rules after the
    // policy's (unless it opted out), but for those of a simulation of a type the policy's rules
    // name themselves; then the rules and their simulations open each session and generation,
    // after the effects.
    void DeclareSimulations()
    {
        if (_context.ProtocolVersion < 4) return;
        if (!_withoutDefaultPackage && _context.DefaultPackage is { } package)
        {
            var given = _simulationRules.Select(r => r.Simulation?.GetType()).OfType<Type>().ToHashSet();
            var more = package.SimulationRules().Where(r => r.Simulation is not { } s || !given.Contains(s.GetType())).ToList();
            int named = _simulationRules.Concat(more).Select(r => r.Simulation).OfType<WindowSimulation>().Distinct(ReferenceEqualityComparer.Instance).Count();
            if (named > SimulationSet.MaxSimulations)
                throw new SimulationException(
                    $"the policy's rules and kokeWM's default package's name {named} simulations, past the contract's {SimulationSet.MaxSimulations}; name fewer, or call WithoutDefaultPackage()");
            if (_simulationRules.Count + more.Count > SimulationSet.MaxRules)
                throw new SimulationException(
                    $"the policy's {_simulationRules.Count} simulation rules and kokeWM's default package's {more.Count} are past the contract's {SimulationSet.MaxRules}; give fewer, or call WithoutDefaultPackage()");
            _simulationRules.AddRange(more);
        }
        if (_simulationRules.Count == 0) return;
        var set = new SimulationSet(_context, _simulationRules, _effectSet?.Effects ?? []);
        _openers.Add(set.Open);
        foreach (var kind in SimulationSet.Heard)
        {
            if (!_handlers.TryGetValue(kind, out var list)) _handlers[kind] = list = [];
            list.Add(set.Handle);
        }
    }

    // From stage 4: the shaders the policy declares and those its effects draw with, each once (by
    // its key), sent before every other declaration of each session and generation, which opens
    // with the session's marks of the shaders sent forgotten (A2: its decorations' fills go again
    // too). kokeWM's refusals of shaders are logged on every connection of stage 4, those of the
    // shaders its decorations' fills send themselves among them (CX18-4).
    void DeclareShaders()
    {
        var shaders = _shaders
            .Concat((_effectSet?.Effects ?? []).Select(e => e.Shader?.Shader).OfType<Shader>())
            .DistinctBy(s => s.Key)
            .ToList();
        if (_context.ProtocolVersion < 4)
        {
            if (shaders.Count > 0)
                _context.Log.WriteLine(
                    $"the policy's shaders need stage 4 of the contract; kokeWM chose stage {_context.ProtocolVersion}: they are not sent");
            return;
        }
        if (shaders.Count > ShaderSet.MaxShaders)
            throw new ShaderException($"the policy declares {shaders.Count} shaders, past the {ShaderSet.MaxShaders} kokeWM holds a connection");
        var set = new ShaderSet(_context, shaders);
        _openers.Insert(0, set.Open);
        foreach (var kind in ShaderSet.Heard)
        {
            if (!_handlers.TryGetValue(kind, out var list)) _handlers[kind] = list = [];
            list.Add(set.Handle);
        }
    }

    /// <summary>
    /// Allows a window's activation when <paramref name="rule"/> says so (by default
    /// <see cref="Activation.FromFocused"/>; <see cref="Activation.FromFocusedOrClicked"/> also lets a
    /// notification or a panel the user just clicked hand the focus on, stage 5).
    /// </summary>
    public PolicyBuilder AllowActivation(Func<World, Request.Activate, bool> rule)
    {
        Mutable()._activation = rule;
        return this;
    }

    /// <summary>Runs <paramref name="handler"/> on every event of kind <typeparamref name="TEvent"/>, after the handlers added before it.</summary>
    public PolicyBuilder On<TEvent>(Action<Changes, TEvent> handler)
        where TEvent : Event
    {
        var handlers = Mutable()._handlers;
        if (!handlers.TryGetValue(typeof(TEvent), out var list)) handlers[typeof(TEvent)] = list = [];
        list.Add((c, e) => handler(c, (TEvent)e));
        return this;
    }

    /// <summary>kokeWM refused these parts of the policy's declarations (stage 2), taking the others.</summary>
    public PolicyBuilder OnDeclarationsRefused(Action<Changes, IReadOnlyList<RefusedDeclaration>> handler) =>
        On<Event.DeclarationsRefused>((c, e) => handler(c, e.Declarations));

    /// <summary>A window was shown for the first time.</summary>
    public PolicyBuilder OnWindowMapped(Action<Changes, WindowInfo> handler) =>
        On<Event.WindowMapped>((c, e) => handler(c, e.Window));

    /// <summary>A window went (its id is not used again).</summary>
    public PolicyBuilder OnWindowUnmapped(Action<Changes, WindowId> handler) =>
        On<Event.WindowUnmapped>((c, e) => handler(c, e.Id));

    /// <summary>A window changed, and why.</summary>
    public PolicyBuilder OnWindowChanged(Action<Changes, Event.WindowChanged> handler) => On(handler);

    /// <summary>kokeWM gave a window another rectangle than the policy asked for.</summary>
    public PolicyBuilder OnGeometryTaken(Action<Changes, Event.GeometryTaken> handler) => On(handler);

    /// <summary>Another window has the focus, or (null) none.</summary>
    public PolicyBuilder OnFocusChanged(Action<Changes, WindowId?> handler) =>
        On<Event.FocusChanged>((c, e) => handler(c, e.Id));

    /// <summary>A client rang the bell for a window, or (null) for none (stage 7; <see cref="Event.Bell"/>).</summary>
    public PolicyBuilder OnBell(Action<Changes, WindowId?> handler) =>
        On<Event.Bell>((c, e) => handler(c, e.Window));

    /// <summary>
    /// The user sent the message <paramref name="name"/> (<c>kokectl policy message NAME [BODY]</c>;
    /// stage 8): <paramref name="handler"/> gets its body, which any program of the user's may have
    /// written (<see cref="Event.Message"/>). A name no handler is for does nothing.
    /// </summary>
    /// <exception cref="ArgumentException">The name is empty.</exception>
    public PolicyBuilder OnMessage(string name, Action<Changes, string> handler)
    {
        ArgumentException.ThrowIfNullOrEmpty(name);
        ArgumentNullException.ThrowIfNull(handler);
        return On<Event.Message>((c, e) =>
        {
            if (e.Name == name) handler(c, e.Body);
        });
    }

    /// <summary>The outputs changed: these are all of them now.</summary>
    public PolicyBuilder OnOutputsChanged(Action<Changes, IReadOnlyList<OutputInfo>> handler) =>
        On<Event.OutputsChanged>((c, e) => handler(c, e.Outputs));

    /// <summary>The user started moving or resizing a window.</summary>
    public PolicyBuilder OnInteractiveStarted(Action<Changes, Event.InteractiveStarted> handler) => On(handler);

    /// <summary>Every modifier key is up.</summary>
    public PolicyBuilder OnModifiersReleased(Action<Changes> handler) =>
        On<Event.ModifiersReleased>((c, _) => handler(c));

    /// <summary>The session was locked or unlocked.</summary>
    public PolicyBuilder OnSession(Action<Changes, SessionState> handler) =>
        On<Event.SessionChanged>((c, e) => handler(c, e.State));

    /// <summary>
    /// kokeWM read the policy's bindings and refused these (each with its keys and why; the
    /// configuration's bindings win, say): told after every declaration, empty when it bound them all.
    /// </summary>
    public PolicyBuilder OnBindingsRefused(Action<Changes, IReadOnlyList<RefusedBinding>> handler) =>
        On<Event.BindingsRefused>((c, e) => handler(c, e.Bindings));

    /// <summary>
    /// The policy. It declares its bindings to kokeWM when a session starts (a policy that binds
    /// no keys leaves kokeWM's bindings as they are). The builder cannot be changed afterwards.
    /// </summary>
    /// <exception cref="InvalidOperationException">The policy was built already.</exception>
    /// <exception cref="EffectException">
    /// On a connection of stage 4, the policy's effects and the default package's it does not give
    /// itself are more than 64 together: declare fewer, or call <see cref="WithoutDefaultPackage"/>.
    /// </exception>
    /// <exception cref="ArgumentException">A simulation rule names an effect the policy does not declare, or one not of the kind Move.</exception>
    /// <exception cref="Overview.OverviewException">
    /// An overview mode cannot be declared (<see cref="Overview.OverviewDeclaration.Of"/>), or, on a
    /// connection of stage 4, the policy's modes and the default package's are more than 16
    /// together: declare fewer, or call <see cref="WithoutDefaultPackage"/>.
    /// </exception>
    /// <exception cref="SimulationException">
    /// A simulation a rule names cannot be declared, or, on a connection of stage 4, the policy's
    /// rules and the default package's name more than 8 simulations or are more than 256: name
    /// fewer, or call <see cref="WithoutDefaultPackage"/>.
    /// </exception>
    public IPolicy Build()
    {
        Mutable().DeclareDefaultPackage();
        DeclareSimulations();
        DeclareOverviews();
        DeclareShaders();
        _built = true;
        List<Command> declarations = [];
        if (_animationRules.Count > 0) declarations.Add(new Command.SetAnimationRules([.. _animationRules]));
        if (_snapZones is { } zones) declarations.Add(new Command.DeclareSnapZones(zones));
        if (_context.ProtocolVersion < 2 && (declarations.Count > 0 || _open is not null))
        {
            _context.Log.WriteLine(
                $"the policy's animations and snap zones need stage 2 of the contract; kokeWM chose stage {_context.ProtocolVersion}: they are not sent");
            declarations.Clear();
            _open = null;
        }
        return new BuiltPolicy(_rules, _bindings, _activation, _groupSwitch, _toplevel, _open, declarations, _openers, _handlers, _preparers, _followers, _activated);
    }

    PolicyBuilder Mutable() =>
        _built ? throw new InvalidOperationException("the policy was built already; build another") : this;
}

/// <summary>
/// The policy a <see cref="PolicyBuilder"/> built: the preparers learn from each world kokeWM sent
/// (the workspaces' tags), then each request and event goes to its callback or handlers, then to
/// the followers (the workspaces), on one <see cref="Changes"/>.
/// </summary>
sealed class BuiltPolicy(
    WindowRules rules,
    KeyBindings bindings,
    Func<World, Request.Activate, bool> activation,
    Func<World, Request.ActivateGroup, bool> groupSwitch,
    Func<World, Request.Toplevel, bool> toplevel,
    Transition? open,
    IReadOnlyList<Command> declarations,
    List<Func<World, IReadOnlyList<Command>>> openers,
    Dictionary<Type, List<Action<Changes, Event>>> handlers,
    List<Action<World>> preparers,
    List<Action<Changes>> followers,
    List<Action<Changes, WindowId>> activated) : IPolicy
{
    public Decision Decide(World world, Request request)
    {
        if (request is Request.Toplevel asked) return DecideToplevel(world, asked);
        Prepare(world);
        var changes = new Changes(world);
        switch (request)
        {
            case Request.Manage manage:
                var reply = rules.Decide(new NewWindow(world, manage.Id, manage.Hints));
                if (open is not null && reply is Reply.Manage placed) reply = placed with { Open = open };
                Follow(changes);
                return new Decision(reply, changes.Commands);
            case Request.Activate activate:
                bool allowed = activation(world, activate);
                if (allowed)
                {
                    foreach (var follow in activated) follow(changes, activate.Id);
                }
                Follow(changes);
                return new Decision(new Reply.Allow(allowed), changes.Commands);
            case Request.Binding binding:
                bindings.Run(binding.Callback, changes);
                Follow(changes);
                return new Decision(new Reply.Run(changes.Commands));
            case Request.ActivateGroup switching:
                bool allow = groupSwitch(world, switching);
                Follow(changes);
                return new Decision(new Reply.ActivateGroup(allow), changes.Commands);
            default:
                throw new ArgumentOutOfRangeException(nameof(request), request, "a kind of request this SDK does not know");
        }
    }

    public Decision DecideToplevel(World world, Request.Toplevel request)
    {
        Prepare(world);
        var changes = new Changes(world);
        bool allowed = toplevel(world, request);
        if (allowed && Activates(world, request))
        {
            foreach (var follow in activated) follow(changes, request.Id);
        }
        Follow(changes);
        return new Decision(new Reply.Allow(allowed), changes.Commands);
    }

    // kokeWM finishes an allowed restore of a minimized window as an activate.
    static bool Activates(World world, Request.Toplevel request) => request.Action switch
    {
        ToplevelAction.Activate => true,
        ToplevelAction.SetMinimized { Minimized: false } => world.Window(request.Id) is { Minimized: true },
        _ => false,
    };

    public IReadOnlyList<Command> Notify(World world, Event e)
    {
        Prepare(world);
        var changes = new Changes(world);
        if (handlers.TryGetValue(e.GetType(), out var list))
        {
            foreach (var handler in list) handler(changes, e);
        }
        Follow(changes);
        return changes.Commands;
    }

    public IReadOnlyList<Command> Connected()
    {
        List<Command> opening = [];
        if (bindings.Any) opening.Add(bindings.SetBindings());
        opening.AddRange(declarations);
        return opening;
    }

    public IReadOnlyList<Command> Connected(World world)
    {
        Prepare(world);
        return [.. Connected(), .. openers.SelectMany(open => open(world))];
    }

    void Prepare(World world)
    {
        foreach (var prepare in preparers) prepare(world);
    }

    void Follow(Changes changes)
    {
        foreach (var follow in followers) follow(changes);
    }
}
