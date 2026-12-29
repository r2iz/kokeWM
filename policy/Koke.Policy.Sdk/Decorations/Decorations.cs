// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>The limits of a slot's precompute (m6-plan 4.11: the SDK's row), and the clock it is timed by.</summary>
sealed record PrecomputeLimits
{
    /// <summary>The plan's limits, on the process's clock.</summary>
    public static PrecomputeLimits Plan(uint nodeLimit) => new() { NodeLimit = nodeLimit };

    /// <summary>Build's calls for one slot, the closure's and the check of its purity's.</summary>
    public int BuildCalls { get; init; } = 512;

    /// <summary>The nodes of the combinations' trees, summed.</summary>
    public int CombinedNodes { get; init; } = 262_144;

    /// <summary>The time one slot's or window's precompute takes at most, from its start (and within its call's or opening's).</summary>
    public TimeSpan Time { get; init; } = TimeSpan.FromMilliseconds(250);

    /// <summary>The nodes kokeWM takes in a slot (its handshake's).</summary>
    public uint NodeLimit { get; init; } = UiSession.DefaultNodeLimit;

    /// <summary>The atoms kokeWM switches between in a slot.</summary>
    public int SpaceAtoms { get; init; } = 8;

    /// <summary>The state atoms kokeWM tells a slot's rebuilds of (its <c>rebuild_on</c>'s).</summary>
    public int RebuildAtoms { get; init; } = 8;

    /// <summary>
    /// The time the precomputes of one of the policy's calls (an event's: a rebuild's answer, a
    /// bindable's patch) take together: within the host's watchdog of 100 ms a call.
    /// </summary>
    public TimeSpan CallTime { get; init; } = TimeSpan.FromMilliseconds(50);

    /// <summary>
    /// The time the precomputes of a session's or generation's opening take together, every slot's:
    /// within the host's watchdog of 1 s for a start.
    /// </summary>
    public TimeSpan OpeningTime { get; init; } = TimeSpan.FromMilliseconds(500);

    /// <summary>The time since a start, as <see cref="TimeProvider"/> counts it.</summary>
    public TimeProvider Clock { get; init; } = TimeProvider.System;
}

/// <summary>
/// The decorations of a policy (ADR-031 decisions 31, 32, 44, 46; m6-plan K4): each a slot whose
/// declaration it compiles and sends when a session or generation opens, whose rebuilds it answers
/// with a window's patch, whose clicks it passes to the nodes' callbacks, and whose bindables'
/// changes it sends as patches. It sends the images the declarations name before them, once a
/// connection (<see cref="UiSession"/>).
/// </summary>
sealed class DecorationSet
{
    /// <summary>The kinds of events the decorations hear.</summary>
    public static readonly Type[] Heard =
    [
        typeof(Event.UiClicked), typeof(Event.UiStateNotice), typeof(Event.ImagesEvicted),
        typeof(Event.DeclarationsRefused), typeof(Event.WindowUnmapped),
    ];

    readonly PolicyContext _context;
    readonly PrecomputeLimits _limits;
    readonly DeclarationBudget _budget;
    readonly List<Slot> _slots;
    // The emission whose undo puts the slots back as they were before it (UiSession.BeginEmission),
    // and the windows kokeWM told it unmapped meanwhile, which the undo forgets again.
    object? _held;
    List<WindowId> _unmapped = [];
    // The call whose precomputes share the call's time (the builder gives each call one Changes),
    // and its deadline, from when its first began.
    Changes? _call;
    Deadline? _callDeadline;

    public DecorationSet(PolicyContext context, IReadOnlyList<DecorationComponent> decorations, PrecomputeLimits? limits = null, DeclarationBudget? budget = null)
    {
        _context = context;
        _limits = limits ?? PrecomputeLimits.Plan(context.Ui.NodeLimit);
        _budget = budget ?? DeclarationBudget.Plan;
        _slots = [.. decorations.Select((d, i) => new Slot(new UiSlotId((uint)i + 1), d ?? throw new ArgumentNullException(nameof(decorations))))];
    }

    /// <summary>
    /// One decoration's slot: its declaration as kokeWM has it, and the windows it rebuilt. It
    /// watches the bindables they read (the declaration's insets' too), and those alone.
    /// </summary>
    sealed class Slot(UiSlotId id, DecorationComponent decoration)
    {
        readonly Dictionary<WindowId, (IReadOnlyList<bool> Atoms, Compiled Tree)> _windows = [];
        HashSet<IBindable> _watched = [];

        public UiSlotId Id { get; } = id;

        public DecorationComponent Decoration { get; } = decoration;

        public uint Revision { get; set; }

        public Compiled? Declared
        {
            get;
            set
            {
                field = value;
                Counts = value is null ? new() : DeclarationCounts.Of(value.Decoration);
                Watch();
            }
        }

        /// <summary>What the declaration holds of kokeWM's whole budget.</summary>
        public DeclarationCounts Counts { get; private set; } = new();

        /// <summary>The windows whose rebuild answered with a tree of their own: their inputs and that tree.</summary>
        public IReadOnlyDictionary<WindowId, (IReadOnlyList<bool> Atoms, Compiled Tree)> Windows => _windows;

        /// <summary><paramref name="window"/>'s tree is <paramref name="tree"/>, of its rebuild inputs <paramref name="atoms"/>.</summary>
        public void Keep(WindowId window, IReadOnlyList<bool> atoms, Compiled tree)
        {
            _windows[window] = (atoms, tree);
            Watch();
        }

        /// <summary><paramref name="window"/> has the slot's tree.</summary>
        public void Forget(WindowId window)
        {
            if (_windows.Remove(window)) Watch();
        }

        /// <summary>Every window has the slot's tree.</summary>
        public void ForgetWindows()
        {
            _windows.Clear();
            Watch();
        }

        /// <summary>Whether a bindable it read changed since it was sent.</summary>
        public bool Dirty { get; set; }

        /// <summary>Whether the declaration was sent again for an image kokeWM did not hold (once).</summary>
        public bool Resent { get; set; }

        /// <summary>What the windows' rebuilds read first, which its declarations hold since.</summary>
        public Learned Learned { get; } = new();

        /// <summary>Whether a rebuild learned something since the slot was declared.</summary>
        public bool Relearned { get; set; }

        void Changed() => Dirty = true;

        /// <summary>What puts back what kokeWM holds of the slot as it is now: its revision, declaration and windows' trees.</summary>
        public Action Held()
        {
            var (revision, declared, windows, resent) = (Revision, Declared, _windows.ToList(), Resent);
            return () =>
            {
                Revision = revision;
                Resent = resent;
                _windows.Clear();
                foreach (var (window, tree) in windows) _windows[window] = tree;
                Declared = declared;
            };
        }

        void Watch()
        {
            var now = new HashSet<IBindable>(Declared?.Bindables ?? []);
            foreach (var (_, tree) in _windows.Values) now.UnionWith(tree.Bindables);
            foreach (var bindable in _watched.Except(now)) bindable.Changed -= Changed;
            foreach (var bindable in now.Except(_watched)) bindable.Changed += Changed;
            _watched = now;
        }
    }

    /// <summary>The commands a session or generation opens with: every slot declared whole.</summary>
    /// <exception cref="DecorationException">
    /// A decoration cannot be declared, or the declarations are past kokeWM's whole budget (the
    /// generation does not start).
    /// </exception>
    public IReadOnlyList<Command> Open(World world)
    {
        Hold();
        var opening = Deadline.After(_limits.Clock, _limits.OpeningTime);
        var compiled = _slots.Select(slot => Precompute.Slot(slot.Decoration, _limits, opening, Stage5, slot.Learned)).ToList();
        if (_budget.Over(compiled.Aggregate(new DeclarationCounts(), (sum, c) => sum + DeclarationCounts.Of(c.Decoration))) is { } over)
            throw new DecorationException($"the decorations' declarations hold more than {over} in all their slots, which kokeWM does not take (m6-plan 4.11)");
        return [.. _slots.Zip(compiled).SelectMany(p => Declare(p.First, p.Second))];
    }

    // The slots as they are, put back when the host does not send what the emission that is open
    // makes of them (once an emission). A change the slots were to send, that the emission took,
    // is to be sent again (Flush, Relearn). A window kokeWM told unmapped in the emission stays
    // forgotten: the undo, which runs from the last change back, forgets it again after it put
    // the slots' windows' trees back (J-4085).
    void Hold()
    {
        if (_context.Ui.Emission is not { } emission || ReferenceEquals(emission, _held)) return;
        _held = emission;
        List<WindowId> unmapped = [];
        _unmapped = unmapped;
        _context.Ui.Undoable(() =>
        {
            foreach (var slot in _slots)
            {
                foreach (var window in unmapped) slot.Forget(window);
            }
        });
        foreach (var slot in _slots) _context.Ui.Undoable(slot.Held());
    }

    // Which of kokeWM's whole budget the declarations are past with `slot`'s as `compiled`; null: none.
    string? OverBudget(Slot slot, Compiled compiled) =>
        _budget.Over(_slots.Where(s => s != slot).Aggregate(DeclarationCounts.Of(compiled.Decoration), (sum, s) => sum + s.Counts));

    // The deadline of the precomputes in the call of `changes`: the call's time from its first.
    Deadline During(Changes changes)
    {
        if (!ReferenceEquals(_call, changes) || _callDeadline is null)
        {
            _call = changes;
            _callDeadline = Deadline.After(_limits.Clock, _limits.CallTime);
        }
        return _callDeadline;
    }

    /// <summary>What <paramref name="e"/> asks of the decorations, added to <paramref name="changes"/>.</summary>
    public void Handle(Changes changes, Event e)
    {
        Hold();
        switch (e)
        {
            case Event.UiClicked clicked:
                Clicked(changes, clicked);
                break;
            case Event.UiStateNotice notice:
                Rebuild(changes, notice);
                break;
            case Event.ImagesEvicted evicted:
                foreach (var key in evicted.Keys) _context.Ui.Forget(key);
                break;
            case Event.DeclarationsRefused refused:
                Refused(changes, refused.Declarations);
                break;
            case Event.WindowUnmapped unmapped:
                foreach (var slot in _slots) slot.Forget(unmapped.Id);
                if (_context.Ui.Emission is not null) _unmapped.Add(unmapped.Id);
                break;
        }
    }

    /// <summary>The patches of the slots whose bindables changed, added to <paramref name="changes"/>.</summary>
    public void Flush(Changes changes)
    {
        Hold();
        foreach (var slot in _slots.Where(s => s.Dirty))
        {
            slot.Dirty = false;
            _context.Ui.Undoable(() => slot.Dirty = true);
            Compiled now;
            try
            {
                now = Precompute.Slot(slot.Decoration, _limits, During(changes), Stage5, slot.Learned);
            }
            catch (DecorationException e)
            {
                _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: a bindable changed and it cannot be declared now; kokeWM keeps the declaration before: {e.Message}");
                continue;
            }
            if (OverBudget(slot, now) is { } over)
            {
                _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: a bindable changed and the declarations would hold more than {over} in all their slots; kokeWM keeps the declaration before");
                continue;
            }
            var before = slot.Declared!;
            bool insets = now.Decoration.Insets != before.Decoration.Insets || now.Decoration.InsetsCases != before.Decoration.InsetsCases;
            if (now.Decoration with { Root = before.Decoration.Root, Insets = before.Decoration.Insets, InsetsCases = before.Decoration.InsetsCases } != before.Decoration
                || TreeDiff.Ops(before.Decoration.Root, now.Decoration.Root, added: insets ? 1 : 0) is not { } ops)
            {
                Send(changes, Declare(slot, now));
                continue;
            }
            if (insets) ops.Add(new UiOp.SetInsets(now.Decoration.Insets ?? new UiInsets(0, 0, 0, 0), now.Decoration.InsetsCases));
            SayFixed(slot, now);
            slot.Declared = now;
            if (ops.Count > 0) Send(changes, [.. Images(now), new Command.UiPatch(slot.Id, slot.Revision, [.. ops])]);
            // A window whose tree is not built again has the slot's since (an empty patch: kokeWM
            // keeps a window's patch over the slot's patches until then).
            foreach (var (window, (atoms, _)) in slot.Windows.ToList())
            {
                if (WindowPatch(slot, window, atoms, changes.World, During(changes)) is { } patch) Send(changes, patch);
            }
            Relearn(changes, slot);
        }
    }

    bool Stage5 => _context.ProtocolVersion >= 5;

    // The atoms `now` fixed false that the slot's declaration before did not, said in the log
    // (once: not again for a declaration sent again or patched).
    void SayFixed(Slot slot, Compiled now)
    {
        foreach (var (atom, why) in now.Fixed.Where(f => slot.Declared?.Fixed.Any(b => b.Atom == f.Atom) != true))
        {
            string effect = atom is UiAtom.State { Value: UiStateAtom.Captured }
                ? "the window's look while shared does not change"
                : "the window's look does not depend on whether its app icon is available";
            _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: {Evaluation.Describe(atom)} is left out of this declaration ({why}): {effect}");
        }
    }

    // The slot declared as `compiled`, on a new revision: its windows' trees are kokeWM's to ask
    // for again.
    List<Command> Declare(Slot slot, Compiled compiled)
    {
        SayFixed(slot, compiled);
        slot.Revision = _context.Ui.NextRevision();
        slot.ForgetWindows();
        slot.Declared = compiled;
        slot.Resent = false;
        return [.. Images(compiled), new Command.UiDeclare(slot.Id, slot.Revision, compiled.Decoration)];
    }

    // The shaders (stage 4: once a generation) and the images `compiled` names that kokeWM may
    // not hold, to send before it.
    IEnumerable<Command> Images(Compiled compiled) =>
        compiled.Shaders.Values
            .Where(shader => _context.ProtocolVersion >= 4 && _context.Ui.ToSendShader(shader.Key))
            .Select(shader => (Command)new Command.DeclareShader(shader))
            .Concat(compiled.Images.Values.Where(image => _context.Ui.ToSend(image.Key)).Select(image => new Command.DeclareImage(image)))
            .ToList();

    static void Send(Changes changes, IEnumerable<Command> commands)
    {
        foreach (var command in commands) changes.Append(command);
    }

    void Clicked(Changes changes, Event.UiClicked clicked)
    {
        if (Of(clicked.Slot, clicked.Revision) is not { } slot) return;
        var clicks = slot.Windows.TryGetValue(clicked.Window, out var own) ? own.Tree.Clicks : slot.Declared!.Clicks;
        if (clicks.TryGetValue(clicked.Node.Value, out var callback)) callback(changes, new UiClick(clicked.Window, clicked.Button));
    }

    void Rebuild(Changes changes, Event.UiStateNotice notice)
    {
        if (Of(notice.Slot, notice.Revision) is not { } slot) return;
        var patch = WindowPatch(slot, notice.Window, notice.Atoms, changes.World, During(changes))
            ?? SlotsTree(slot, notice.Window);
        var last = (Command.UiPatch)patch[^1];
        patch[^1] = last with { RebuildId = notice.RebuildId };
        Send(changes, patch);
        Relearn(changes, slot);
    }

    // The slot declared again with what its windows' rebuilds learned (after the answers that went
    // without it): kokeWM switches on it, or tells it as rebuild inputs, since. The slot's own tree
    // is the same with the texts, which are declared though it cannot be made again with the atoms.
    void Relearn(Changes changes, Slot slot)
    {
        if (!slot.Relearned) return;
        slot.Relearned = false;
        _context.Ui.Undoable(() => slot.Relearned = true);
        var (declared, learned) = (slot.Declared!, slot.Learned);
        var now = learned.Atoms.All(declared.Knows) ? null : WithLearned(changes, slot);
        now ??= declared.RebuiltOn(learned.Title, learned.AppId);
        if (!ReferenceEquals(now, declared)) Send(changes, Declare(slot, now));
    }

    // The slot's declaration with all that was learned; null when it cannot be declared so.
    Compiled? WithLearned(Changes changes, Slot slot)
    {
        Compiled compiled;
        try
        {
            compiled = Precompute.Slot(slot.Decoration, _limits, During(changes), Stage5, slot.Learned);
        }
        catch (DecorationException e)
        {
            _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: a rebuild read state its declaration does not hold, and it cannot be declared with it: {e.Message}");
            return null;
        }
        if (OverBudget(slot, compiled) is { } over)
        {
            _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: a rebuild read state its declaration does not hold, and declared with it the declarations would hold more than {over} in all their slots");
            return null;
        }
        return compiled;
    }

    // The patch of `window`'s tree, for its rebuild inputs `atoms`, against the slot's: an empty
    // one when it is not built (a limit was passed, Build cannot make it, or its root has another
    // id than the slot's: the slot's tree), and null when the window is not in the world.
    List<Command>? WindowPatch(Slot slot, WindowId window, IReadOnlyList<bool> atoms, World world, Deadline deadline)
    {
        var declared = slot.Declared!;
        if (world.Window(window) is not { } info)
        {
            slot.Forget(window);
            return null;
        }
        Compiled? tree;
        Unheld unheld;
        try
        {
            (tree, unheld) = Precompute.Window(slot.Decoration, _limits, deadline, declared, atoms, info.Title, info.AppId, Stage5);
        }
        catch (DecorationException e)
        {
            return KeepsTheSlots(slot, window, $"cannot be built: {e.Message}");
        }
        if (slot.Learned.Add(unheld)) slot.Relearned = true;
        if (tree is null)
        {
            bool asked = unheld.Title || unheld.AppId;
            return KeepsTheSlots(slot, window, asked ? "is to be built with the title or the app id, which it is asked again with" : "is past the precompute's limits");
        }
        if (TreeDiff.Ops(declared.Decoration.Root, tree.Decoration.Root) is not { } ops)
            return KeepsTheSlots(slot, window, "has a root of another id than the slot's, which no window's patch makes");
        slot.Keep(window, atoms, tree);
        return [.. Images(tree), new Command.UiPatch(slot.Id, slot.Revision, [.. ops]) { Window = window }];
    }

    List<Command> KeepsTheSlots(Slot slot, WindowId window, string why)
    {
        _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: window {window.Index}.{window.Generation}'s tree {why}; it keeps the slot's");
        return SlotsTree(slot, window);
    }

    // `window` has the slot's tree: its patch is empty.
    static List<Command> SlotsTree(Slot slot, WindowId window)
    {
        slot.Forget(window);
        return [new Command.UiPatch(slot.Id, slot.Revision, []) { Window = window }];
    }

    void Refused(Changes changes, IReadOnlyList<RefusedDeclaration> refused)
    {
        foreach (var r in refused.Where(r => r.Kind == DeclarationKind.Ui))
        {
            if (r.Slot is not { } id || _slots.FirstOrDefault(s => s.Id == id) is not { Declared: { } declared } slot) continue;
            switch (r.Reason)
            {
                case DeclarationRefusal.UnknownImage when r.Image is { } key:
                    _context.Ui.Forget(key);
                    if (slot.Resent)
                    {
                        _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: kokeWM again does not hold an image its declaration names; it is not sent again");
                        continue;
                    }
                    Send(changes, Declare(slot, declared));
                    slot.Resent = true;
                    break;
                case DeclarationRefusal.UnknownShader when r.Shader is { } key:
                    // Stage 4: kokeWM did not hold a shader a fill names (its key was forgotten
                    // with the refusal): the shader and the declaration go again, once.
                    _context.Ui.ForgetShader(key);
                    if (slot.Resent)
                    {
                        _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: kokeWM again does not hold a shader its declaration names; it is not sent again");
                        continue;
                    }
                    Send(changes, Declare(slot, declared));
                    slot.Resent = true;
                    break;
                case DeclarationRefusal.Stale:
                    Send(changes, Declare(slot, declared));
                    break;
                default:
                    _context.Log.WriteLine($"{slot.Decoration.GetType().Name}: kokeWM refused its declaration: {r.Detail}");
                    break;
            }
        }
    }

    // The slot of `id` whose declaration is `revision`; null for another (a stale event).
    Slot? Of(UiSlotId id, uint revision) => _slots.FirstOrDefault(s => s.Id == id && s.Revision == revision && s.Declared is not null);
}
