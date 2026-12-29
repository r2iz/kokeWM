// SPDX-License-Identifier: MIT
using System.Text;

namespace Koke.Policy.Sdk.Decorations;

/// <summary>What a decoration is declared as, for the slot or for one window's rebuild inputs.</summary>
sealed record Compiled
{
    public required UiDecoration Decoration { get; init; }

    /// <summary>The atoms kokeWM switches between, in the order of the combinations' bits.</summary>
    public required IReadOnlyList<UiAtom> Space { get; init; }

    /// <summary>What kokeWM tells of each window for the policy to rebuild it.</summary>
    public required UiRebuildInputs Rebuild { get; init; }

    /// <summary>The matchers kokeWM does not switch on, which a rebuild reads of the title and the app id itself.</summary>
    public required IReadOnlyList<UiAtom.Matcher> RebuiltMatchers { get; init; }

    /// <summary>The callbacks of the nodes the policy hears the clicks of, by id.</summary>
    public required IReadOnlyDictionary<uint, Action<Changes, UiClick>> Clicks { get; init; }

    /// <summary>The images the tree names.</summary>
    public required IReadOnlyDictionary<UiImageKey, UiImage> Images { get; init; }

    /// <summary>The shaders the tree's fills name (stage 4; <see cref="Shaders.Shader.Fill"/>).</summary>
    public IReadOnlyDictionary<Shaders.ShaderKey, Shaders.Shader> Shaders { get; init; } = new Dictionary<Shaders.ShaderKey, Shaders.Shader>();

    /// <summary>The bindables Build read.</summary>
    public required IReadOnlyCollection<IBindable> Bindables { get; init; }

    /// <summary>
    /// The compositor-only atoms fixed false for this declaration, and why. Its runs, a window's too, read them false.
    /// </summary>
    public IReadOnlyList<(UiAtom Atom, string Why)> Fixed { get; init; } = [];

    /// <summary>Whether it switches on <paramref name="atom"/>, rebuilds on it or fixes it.</summary>
    public bool Knows(UiAtom atom) =>
        Space.Contains(atom) || Rebuild.Atoms.Contains(atom) || RebuiltMatchers.Contains(atom) || Fixed.Any(f => f.Atom == atom);

    /// <summary>
    /// The same that rebuilds on the title and the app id too, for the windows' trees (it reads
    /// them nowhere itself: a tree that does is declared with them): itself when it does already.
    /// </summary>
    public Compiled RebuiltOn(bool title, bool appId)
    {
        var rebuild = Rebuild with { Title = Rebuild.Title || title, AppId = Rebuild.AppId || appId };
        return rebuild == Rebuild ? this : this with { Rebuild = rebuild, Decoration = Decoration with { RebuildOn = rebuild } };
    }
}

/// <summary>
/// The precompute of a decoration (ADR-031 decisions 31-33; m6-plan 4.3a's precompute conditions,
/// 4.11's SDK row): <c>Build</c> run on a recording state, the atoms it reads collected and their
/// combinations run until no run finds another (an atom first read down a branch too), each
/// combination's tree laid over the others by structural id into one tree with <c>present</c> and
/// <c>cases</c>, and the insets of <c>Insets</c> as the insets' cases. What cannot be precomputed
/// moves into the rebuild's inputs: a title or app id read as text, the atoms past the space's 8
/// (state atoms before matchers, the insets' first of all; at most 8 state atoms, past which the
/// decoration is refused rather than declared as kokeWM refuses it), from the back one by one while a limit
/// is passed (the calls, the combined nodes, the cases, the slot's nodes), all but the insets' at
/// once past the deadline (it does not come back), and an atom that moves the ClientArea (unless it
/// is the insets': then the decoration is refused). One deadline times the whole precompute: the
/// insets' runs, every attempt's Build calls and the merge of its combinations; it refuses neither
/// a slot's first Build call nor a slot's space without atoms (nothing to move), but every Build
/// call of a window's (it has the slot's tree). The compositor-only states Captured and HasIcon
/// take their place right after the insets' atoms. When they would move to the rebuild (the
/// deadline, a limit, the ClientArea), they are fixed false (<see cref="Compiled.Fixed"/>),
/// including when a full rebuild cannot take another state atom.
/// </summary>
sealed class Precompute
{
    readonly DecorationComponent _decoration;
    readonly PrecomputeLimits _limits;
    readonly Deadline _deadline;
    // The rebuild's inputs so far: the state atoms and the matchers kokeWM does not switch on, with
    // the values a run gives them.
    readonly List<UiAtom> _rebuilt = [];
    readonly List<UiAtom.Matcher> _rebuiltMatchers = [];
    readonly Dictionary<UiAtom, bool> _rebuiltValues = [];
    readonly string _title, _appId;
    // The atoms Insets reads, which stay in the space (the insets' cases are over them), and the
    // bindables it reads.
    List<UiAtom> _insetsAtoms = [];
    readonly HashSet<IBindable> _insetsBindables = [];
    // The atoms a window's rebuild read first (the slot's tree never reads them): the slot's
    // space takes them after the atoms its own tree reads.
    readonly IReadOnlyCollection<UiAtom> _learned;
    // The atoms a window's run read that the slot does not know (false in that run).
    readonly List<UiAtom> _unknown = [];
    // The compositor-only atoms fixed false, and why.
    readonly List<(UiAtom Atom, string Why)> _fixed = [];
    readonly bool _stage5;
    bool _readTitle, _readAppId;
    // Whether it is a window's: its deadline refuses every Build call, even in a space without
    // atoms (it has the slot's tree to fall back on).
    readonly bool _window;
    // Whether the deadline lets the next Build call through: a slot's first.
    bool _firstCall;

    Precompute(DecorationComponent decoration, PrecomputeLimits limits, Deadline deadline, string title, string appId, IReadOnlyCollection<UiAtom> learned, bool window, bool stage5)
    {
        (_decoration, _limits, _deadline, _title, _appId, _learned, _window, _firstCall, _stage5) = (decoration, limits, deadline.Within(limits.Time), title, appId, learned, window, !window, stage5);
    }

    /// <summary>
    /// The slot's declaration: its inputs that are not in the space, as a new window's (false,
    /// empty texts). <paramref name="learned"/> is what the windows' rebuilds read first, which it
    /// switches on or rebuilds too. It is done by <paramref name="deadline"/> and within the
    /// limits' time from now. <paramref name="stage5"/> enables the session's stage 5 features.
    /// </summary>
    /// <exception cref="DecorationException">The decoration cannot be declared.</exception>
    public static Compiled Slot(DecorationComponent decoration, PrecomputeLimits limits, Deadline deadline, bool stage5, Learned? learned = null) =>
        new Precompute(decoration, limits, deadline, "", "", learned?.Atoms ?? [], window: false, stage5)
        {
            _readTitle = learned?.Title ?? false,
            _readAppId = learned?.AppId ?? false,
        }.Declare();

    /// <summary>
    /// The tree of a window whose rebuild inputs are <paramref name="atoms"/> (in the order of
    /// <paramref name="slot"/>'s) and whose title and app id are these, in the slot's space (null
    /// when it cannot be built there: a limit passed), and what its runs read that the slot neither
    /// switches on nor rebuilds, for the slot to learn. The tree has none of that: kokeWM does not
    /// ask for it again when that changes. A Build that throws after it read such a text may do so of
    /// the empty one it was given: it has no tree. It is done by <paramref name="deadline"/> and
    /// within the limits' time from now. The slot's fixed atoms are false in it, and not to learn.
    /// </summary>
    public static (Compiled? Tree, Unheld Unheld) Window(DecorationComponent decoration, PrecomputeLimits limits, Deadline deadline, Compiled slot, IReadOnlyList<bool> atoms, string title, string appId, bool stage5)
    {
        var held = slot.Rebuild;
        var precompute = new Precompute(decoration, limits, deadline, held.Title ? Matching.Cut(title) : "", held.AppId ? appId : "", [], window: true, stage5);
        for (int i = 0; i < slot.Rebuild.Atoms.Count; i++)
            precompute.Rebuild(slot.Rebuild.Atoms[i], i < atoms.Count && atoms[i]);
        foreach (var matcher in slot.RebuiltMatchers) precompute.Rebuild(matcher, false);
        foreach (var (atom, _) in slot.Fixed) precompute.Rebuild(atom, false);
        Unheld Read() => new(precompute._unknown, precompute._readTitle && !held.Title, precompute._readAppId && !held.AppId);
        Outcome? outcome = null;
        try
        {
            outcome = precompute.Attempt([.. slot.Space], grow: false, purity: false);
        }
        catch
        {
            if (Read() is { Title: false, AppId: false }) throw;
        }
        var unheld = Read();
        if (outcome is not Outcome.Done done) return (null, unheld);
        var window = precompute.Compile(done, slot.Space, slot.Decoration.Insets, slot.Decoration.InsetsCases);
        return (window with { Decoration = slot.Decoration with { Root = done.Root }, Rebuild = slot.Rebuild, RebuiltMatchers = slot.RebuiltMatchers, Fixed = slot.Fixed }, unheld);
    }

    abstract record Outcome
    {
        /// <summary>The runs found more atoms than the space holds: the atoms in their space's order.</summary>
        public sealed record Overflow(List<UiAtom> Order) : Outcome;

        /// <summary>A limit was passed: <paramref name="What"/>.</summary>
        public sealed record Over(List<UiAtom> Order, string What) : Outcome;

        /// <summary>The deadline was reached with atoms in the space (in a window's, with any).</summary>
        public sealed record Late(List<UiAtom> Order) : Outcome;

        /// <summary>These atoms of the space (in its order) move the ClientArea.</summary>
        public sealed record ClientAreaMoves(List<UiAtom> Order, List<UiAtom> Atoms) : Outcome;

        public sealed record Done(List<UiAtom> Order, Merger Merged, UiNode Root, List<Evaluation> Runs) : Outcome;
    }

    Compiled Declare()
    {
        var (insetsAtoms, insetsOf) = Insets();
        _insetsAtoms = insetsAtoms;
        bool purity = true;
        while (true)
        {
            var outcome = Attempt(insetsAtoms, grow: true, purity);
            purity = false;
            switch (outcome)
            {
                case Outcome.Overflow overflow:
                    foreach (var atom in overflow.Order.Skip(_limits.SpaceAtoms).Reverse())
                    {
                        if (!Move(atom, $"more than {_limits.SpaceAtoms} atoms", overflow.Order)) break;
                    }
                    break;
                case Outcome.Over over:
                    if (over.Order.Count == 0)
                        throw new DecorationException($"{Name} is past {over.What} even without state to switch on");
                    Move(over.Order[^1], over.What, over.Order);
                    break;
                case Outcome.Late late:
                    // From the back too, so that a refusal names the last atom.
                    var moving = late.Order.Where(a => !insetsAtoms.Contains(a)).Reverse().DefaultIfEmpty(late.Order[^1]);
                    foreach (var atom in moving.ToList())
                    {
                        if (!Move(atom, $"{_deadline.Length.TotalMilliseconds} ms", late.Order)) break;
                    }
                    break;
                case Outcome.ClientAreaMoves moves:
                    // Fix one compositor-only atom first, then see whether the others still move it.
                    if (moves.Atoms.LastOrDefault(IsCompositorOnly) is { } fixedAtom)
                    {
                        Fix(fixedAtom, "it moves the ClientArea");
                        break;
                    }
                    foreach (var atom in moves.Atoms)
                    {
                        if (insetsAtoms.Contains(atom))
                            throw new DecorationException($"{Name}'s ClientArea moves to another parent with {Evaluation.Describe(atom)}, which its insets read: the window's area changes with its configure, not by a rebuild");
                        if (!Move(atom, "it moves the ClientArea", moves.Order)) break;
                    }
                    break;
                case Outcome.Done done:
                    var (insets, cases) = InsetsCases(insetsAtoms, insetsOf, done.Order);
                    return Compile(done, done.Order, insets, cases);
            }
        }
    }

    string Name => _decoration.GetType().Name;

    // `atom` of the space `order` is no longer switched on but rebuilt (false in the slot's tree),
    // or fixed false if kokeWM alone knows it. When the rebuild's atoms are full and a
    // compositor-only atom is still in the space, that is fixed false instead and `atom` stays (false:
    // the next attempt finds whether the space holds it now).
    bool Move(UiAtom atom, string why, List<UiAtom> order)
    {
        if (_insetsAtoms.Contains(atom))
            throw new DecorationException($"{Name} cannot be precomputed ({why}) with the atoms its insets read alone");
        if (IsCompositorOnly(atom))
        {
            Fix(atom, why);
            return true;
        }
        if (atom is UiAtom.Matcher matcher)
        {
            _rebuiltMatchers.Add(matcher);
        }
        else
        {
            if (_rebuilt.Count >= _limits.RebuildAtoms)
            {
                if (order.LastOrDefault(a => IsCompositorOnly(a) && !_rebuiltValues.ContainsKey(a)) is { } fixedAtom)
                {
                    Fix(fixedAtom, $"{why}, and the {_limits.RebuildAtoms} atoms it rebuilds on hold");
                    return false;
                }
                throw new DecorationException($"{Name} cannot be precomputed ({why}): it reads more state than kokeWM switches on and the {_limits.RebuildAtoms} atoms it rebuilds on hold, {Evaluation.Describe(atom)} too");
            }
            _rebuilt.Add(atom);
        }
        Rebuild(atom, false);
        return true;
    }

    // `atom` is false in every run of this declaration and in no space or rebuild input.
    void Fix(UiAtom atom, string why)
    {
        _fixed.Add((atom, why));
        _rebuiltValues[atom] = false;
    }

    static bool IsCompositorOnly(UiAtom atom) => atom is UiAtom.State { Value: UiStateAtom.Captured or UiStateAtom.HasIcon };

    void Rebuild(UiAtom atom, bool value) =>
        _rebuiltValues[atom] = atom is UiAtom.Matcher matcher ? Matching.Holds(matcher, _title, _appId) : value;

    // The value a run gives `atom`: a rebuild input's, its combination's in the space, or (null)
    // none yet, for an atom found for the first time.
    bool? Given(UiAtom atom, List<UiAtom> space, int combination, bool grow)
    {
        if (_rebuiltValues.TryGetValue(atom, out bool value)) return value;
        int at = space.IndexOf(atom);
        if (at >= 0) return (combination & (1 << at)) != 0;
        return grow ? null : false;
    }

    // A run of Build and the combinations it covers: those whose bits of `Mask` are `Bits` (the
    // atoms it read and their values; the atoms not in the space aside).
    sealed record Run(Evaluation Evaluation, BuiltNode Tree, int Mask, int Bits);

    static (int Mask, int Bits) Coverage(Evaluation run, List<UiAtom> space)
    {
        int mask = 0, bits = 0;
        foreach (var (atom, value) in run.Values)
        {
            int at = space.IndexOf(atom);
            if (at < 0) continue;
            mask |= 1 << at;
            if (value) bits |= 1 << at;
        }
        return (mask, bits);
    }

    BuiltNode RunBuild(Evaluation evaluation)
    {
        _firstCall = false;
        try
        {
            return evaluation.Run(() => Resolver.Root(_decoration, new DecorationState(evaluation), evaluation));
        }
        finally
        {
            _readTitle |= evaluation.ReadTitle;
            _readAppId |= evaluation.ReadAppId;
        }
    }

    Outcome Attempt(List<UiAtom> start, bool grow, bool purity)
    {
        var space = new List<UiAtom>(start);
        space.AddRange(_learned.Where(a => !_rebuiltValues.ContainsKey(a) && !space.Contains(a)));
        var runs = new List<Run>();
        int calls = 0;
        // The combinations below it are covered: a run never uncovers one, and an atom found
        // later is false in the run that found it (its bit is above theirs).
        int next = 0;
        while (true)
        {
            if (space.Count > _limits.SpaceAtoms) return new Outcome.Overflow(Order(space, start, _learned));
            while (next < 1 << space.Count && runs.Any(r => (next & r.Mask) == r.Bits)) next++;
            if (next >= 1 << space.Count) break;
            int c = next;
            if (calls >= _limits.BuildCalls) return new Outcome.Over(Order(space, start, _learned), $"{_limits.BuildCalls} calls of Build");
            if (!_firstCall && (space.Count > 0 || _window) && _deadline.Passed) return new Outcome.Late(Order(space, start, _learned));
            var evaluation = new Evaluation(atom => Given(atom, space, c, grow), _title, _appId, insets: false, _stage5);
            var tree = RunBuild(evaluation);
            calls++;
            if (purity)
            {
                // The same combination twice: a Build that reads the clock or a counter is caught
                // here (a help, not a proof of purity).
                var again = new Evaluation(atom => Given(atom, space, c, grow), _title, _appId, insets: false, _stage5);
                calls++;
                if (!RunBuild(again).Same(tree) || !again.Reads.SequenceEqual(evaluation.Reads))
                    throw new DecorationException($"{Name}'s Build is not pure: twice in the same state it built two trees (it reads something else than its state: the time, a counter, a random number)");
                purity = false;
            }
            int count = ClientAreas(tree);
            if (count != 1) throw new DecorationException($"{Name}'s tree has {count} ClientAreas; it has exactly one in every state");
            foreach (var atom in evaluation.Reads.Where(a => !_rebuiltValues.ContainsKey(a) && !space.Contains(a)))
            {
                if (grow) space.Add(atom);
                else if (!_unknown.Contains(atom)) _unknown.Add(atom);
            }
            var (mask, bits) = Coverage(evaluation, space);
            runs.Add(new Run(evaluation, tree, mask, bits));
            if (space.Count > 0 && _deadline.Passed) return new Outcome.Late(Order(space, start, _learned));
        }
        var order = Order(space, start, _learned);
        int combinations = 1 << order.Count;
        var trees = new BuiltNode[combinations];
        var ordered = runs.Select(r => (r.Tree, Coverage: Coverage(r.Evaluation, order))).ToList();
        long nodes = 0;
        for (int k = 0; k < combinations; k++)
        {
            trees[k] = ordered.First(r => (k & r.Coverage.Mask) == r.Coverage.Bits).Tree;
            nodes += trees[k].Count;
        }
        if (nodes > _limits.CombinedNodes) return new Outcome.Over(order, $"{_limits.CombinedNodes} nodes in all the combinations");
        var merger = new Merger(combinations, order.Count > 0 ? _deadline : null);
        var root = merger.Root(trees);
        if (merger.Late) return new Outcome.Late(order);
        var moving = ClientAreaMoves(merger, order);
        if (moving.Count > 0) return new Outcome.ClientAreaMoves(order, moving);
        if (root is null) throw new DecorationException($"{Name}'s root is not one node in every state");
        if (merger.CasesOver) return new Outcome.Over(order, $"{Merger.MaxCases} cases of a node");
        if (merger.Nodes > _limits.NodeLimit) return new Outcome.Over(order, $"{_limits.NodeLimit} nodes of a slot");
        if (merger.SumOver() is { } sum) return new Outcome.Over(order, sum);
        return new Outcome.Done(order, merger, root, [.. runs.Select(r => r.Evaluation)]);
    }

    static int ClientAreas(BuiltNode node) => (node.Shape.Content is UiContent.ClientArea ? 1 : 0) + node.Children.Sum(ClientAreas);

    // The atoms whose value alone changes where the ClientArea is.
    static List<UiAtom> ClientAreaMoves(Merger merger, List<UiAtom> order)
    {
        var paths = merger.ClientPaths;
        return [.. order.Where((_, j) => Enumerable.Range(0, paths.Length).Any(k => paths[k] != paths[k ^ (1 << j)]))];
    }

    static bool Covers(Evaluation run, List<UiAtom> space, int combination)
    {
        foreach (var (atom, value) in run.Values)
        {
            int at = space.IndexOf(atom);
            if (at >= 0 && ((combination & (1 << at)) != 0) != value) return false;
        }
        return true;
    }

    // The space's order: the atoms it starts with (the insets', or the slot's whole space for a
    // window), compositor-only states, the other state atoms as first read, those learned from the
    // windows' rebuilds, then the matchers.
    static List<UiAtom> Order(List<UiAtom> space, List<UiAtom> start, IReadOnlyCollection<UiAtom> learned) =>
    [
        .. start,
        .. space.OfType<UiAtom.State>().Where(a => IsCompositorOnly(a) && !start.Contains(a)).OrderBy(a => a.Value),
        .. space.Where(a => a is UiAtom.State && !IsCompositorOnly(a) && !start.Contains(a) && !learned.Contains(a)),
        .. space.Where(a => a is UiAtom.State && !IsCompositorOnly(a) && !start.Contains(a) && learned.Contains(a)),
        .. space.Where(a => a is UiAtom.Matcher && !start.Contains(a)),
    ];

    (List<UiAtom> Atoms, Dictionary<int, UiInsets> Of) Insets()
    {
        var atoms = new List<UiAtom>();
        var runs = new List<(Evaluation Run, UiInsets Insets)>();
        while (true)
        {
            if (atoms.Count > 6) throw new DecorationException($"{Name}'s Insets reads more atoms than the window's state has");
            int c = Enumerable.Range(0, 1 << atoms.Count).FirstOrDefault(k => !runs.Any(r => Covers(r.Run, atoms, k)), -1);
            if (c < 0) break;
            if (runs.Count > 0 && _deadline.Passed)
                throw new DecorationException($"{Name}'s Insets is past {_deadline.Length.TotalMilliseconds} ms with the atoms it reads, which do not move to the rebuild");
            UiInsets Once(out Evaluation evaluation)
            {
                var e = new Evaluation(atom => Given(atom, atoms, c, grow: true), "", "", insets: true, _stage5);
                evaluation = e;
                return e.Run(() => _decoration.InsetsFor(new DecorationState(e)).ToUi());
            }
            var insets = Once(out var run);
            if (runs.Count == 0 && Once(out _) != insets)
                throw new DecorationException($"{Name}'s Insets is not pure: twice in the same state it gave two insets");
            foreach (var atom in run.Reads)
            {
                if (!atoms.Contains(atom)) atoms.Add(atom);
            }
            _insetsBindables.UnionWith(run.Bindables);
            runs.Add((run, insets));
        }
        var of = new Dictionary<int, UiInsets>();
        for (int k = 0; k < 1 << atoms.Count; k++) of[k] = runs.First(r => Covers(r.Run, atoms, k)).Insets;
        return (atoms, of);
    }

    // The insets of the combination 0 of the insets' atoms, and the others as cases over the
    // whole space (whose first atoms are the insets').
    static (UiInsets Insets, UiList<UiInsetsCase> Cases) InsetsCases(List<UiAtom> atoms, Dictionary<int, UiInsets> of, List<UiAtom> space)
    {
        var plain = of[0];
        int mask = (1 << atoms.Count) - 1;
        var cases = of.Where(p => p.Value != plain).GroupBy(p => p.Value, p => p.Key)
            .Select(g => new UiInsetsCase(UiMask.Of([.. Enumerable.Range(0, 1 << space.Count).Where(k => g.Contains(k & mask))]), g.Key))
            .ToList();
        if (cases.Count > Merger.MaxCases) throw new DecorationException($"a decoration has at most {Merger.MaxCases} insets besides its own");
        return (plain, [.. cases]);
    }

    Compiled Compile(Outcome.Done done, IReadOnlyList<UiAtom> space, UiInsets? insets, UiList<UiInsetsCase> cases)
    {
        var rebuild = new UiRebuildInputs
        {
            Atoms = [.. _rebuilt],
            Title = _readTitle || _rebuiltMatchers.Any(m => m.Field == UiMatchField.Title),
            AppId = _readAppId || _rebuiltMatchers.Any(m => m.Field == UiMatchField.AppId),
        };
        bool rebuilds = rebuild.Atoms.Count > 0 || rebuild.Title || rebuild.AppId;
        var images = new Dictionary<UiImageKey, UiImage>();
        var shaders = new Dictionary<Shaders.ShaderKey, Shaders.Shader>();
        var bindables = new HashSet<IBindable>(_insetsBindables);
        foreach (var run in done.Runs)
        {
            foreach (var (key, image) in run.Images) images.TryAdd(key, image);
            foreach (var (key, shader) in run.Shaders) shaders.TryAdd(key, shader);
            bindables.UnionWith(run.Bindables);
        }
        return new Compiled
        {
            Decoration = new UiDecoration
            {
                Root = done.Root,
                Match = _decoration.Match,
                Insets = insets is { Top: 0, Right: 0, Bottom: 0, Left: 0 } ? null : insets,
                Space = space.Count == 0 ? null : new UiStateSpace([.. space]),
                InsetsCases = cases,
                DefaultPackage = _decoration.DefaultPackage,
                RebuildOn = rebuilds ? rebuild : null,
            },
            Space = space,
            Rebuild = rebuild,
            RebuiltMatchers = [.. _rebuiltMatchers],
            Clicks = done.Merged.Clicks,
            Images = images,
            Shaders = shaders,
            Bindables = bindables,
            Fixed = [.. _fixed],
        };
    }
}

/// <summary>
/// Lays the combinations' trees over each other by structural id (ADR-031 decision 31; m6-plan
/// 4.3a): the nodes of one id whose shape (all but the style) is the same in every combination are
/// one node, present where they are, with the style the combinations share and the rest as cases;
/// those whose shape differs are variants (the id's path and their number in the order of the
/// combinations they first appear in), each present where it is; the siblings go in one order
/// that agrees with every combination's, and a parent whose combinations order them otherwise is
/// split into variants by that order. Past its deadline (null: none) it stops, <see cref="Late"/>.
/// </summary>
sealed class Merger(int combinations, Deadline? deadline)
{
    public const int MaxCases = 16;

    // What a slot holds of each in all (m6-plan 4.3a's caps; kokeWM's limits.rs).
    const int MaxText = 64 * 1024, MaxTracks = 4096, MaxBindings = 256, MaxBackdrops = 4;

    // The ids given, and the path each is of.
    readonly Dictionary<uint, string> _ids = [];
    readonly Dictionary<uint, Action<Changes, UiClick>> _clicks = [];

    /// <summary>Where each combination's ClientArea is (its merged path).</summary>
    public string?[] ClientPaths { get; } = new string?[combinations];

    /// <summary>Whether a node has more cases than a node takes.</summary>
    public bool CasesOver { get; private set; }

    /// <summary>The nodes of the merged tree.</summary>
    public int Nodes { get; private set; }

    /// <summary>Whether the deadline stopped the merge (it has no tree).</summary>
    public bool Late { get; private set; }

    sealed class Stopped : Exception;

    // The merged tree's literal text (UTF-8 bytes), tracks, bindings and nodes with a backdrop.
    long _text;
    int _tracks, _bindings, _backdrops;

    /// <summary>Which of the slot's sums the merged tree is past; null: none.</summary>
    public string? SumOver() =>
        _text > MaxText ? $"{MaxText} bytes of text in a slot"
        : _tracks > MaxTracks ? $"{MaxTracks} tracks in a slot"
        : _bindings > MaxBindings ? $"{MaxBindings} bindings in a slot"
        : _backdrops > MaxBackdrops ? $"{MaxBackdrops} nodes with a backdrop in a slot"
        : null;

    public IReadOnlyDictionary<uint, Action<Changes, UiClick>> Clicks => _clicks;

    /// <summary>The tree of <paramref name="trees"/> (one a combination); null when its root is not one node in every combination, or when it is <see cref="Late"/>.</summary>
    public UiNode? Root(BuiltNode[] trees)
    {
        List<UiNode> roots;
        try
        {
            roots = Children("", [.. trees.Select((tree, k) => (k, (IReadOnlyList<BuiltNode>)[tree]))], combinations);
        }
        catch (Stopped)
        {
            Late = true;
            return null;
        }
        return roots.Count == 1 && roots[0].Present is null ? roots[0] : null;
    }

    List<UiNode> Children(string parent, List<(int Combination, IReadOnlyList<BuiltNode> Children)> members, int present)
    {
        var order = Order([.. members.Select(m => m.Children.Select(c => c.Segment).ToList())])
            ?? throw new InvalidOperationException("the children's orders were split before");
        // A segment is one child of a member at most (siblings' segments differ), so each
        // segment's group is in the members' order.
        var bySegment = new Dictionary<string, List<(int Combination, BuiltNode Node)>>();
        foreach (var (combination, children) in members)
        {
            foreach (var child in children)
            {
                if (!bySegment.TryGetValue(child.Segment, out var group)) bySegment[child.Segment] = group = [];
                group.Add((combination, child));
            }
        }
        List<UiNode> nodes = [];
        foreach (var segment in order) nodes.AddRange(Group(parent.Length == 0 ? segment : $"{parent}/{segment}", bySegment[segment], present));
        return nodes;
    }

    List<UiNode> Group(string path, List<(int Combination, BuiltNode Node)> members, int present)
    {
        List<List<(int Combination, BuiltNode Node)>> variants = [];
        foreach (var shape in members.GroupBy(m => m.Node.Shape))
        {
            var ofShape = shape.ToList();
            if (Order([.. ofShape.Select(m => m.Node.Children.Select(c => c.Segment).ToList())]) is not null) variants.Add(ofShape);
            // The children's segments in their order (a list, which compares item by item: a key may
            // hold any character, so no joined string tells two orders apart; CP-M6-3 G6-1).
            else variants.AddRange(ofShape.GroupBy(m => (UiList<string>)[.. m.Node.Children.Select(c => c.Segment)]).Select(g => g.ToList()));
        }
        variants.Sort((a, b) => a[0].Combination.CompareTo(b[0].Combination));
        return [.. variants.Select((variant, i) => Node(variants.Count == 1 ? path : $"{path}~{i}", variant, present))];
    }

    UiNode Node(string path, List<(int Combination, BuiltNode Node)> members, int present)
    {
        if (deadline is { Passed: true }) throw new Stopped();
        uint id = Id(path);
        Nodes++;
        var first = members[0].Node;
        var shape = first.Shape;
        if (shape.Content is UiContent.ClientArea)
        {
            foreach (var (combination, _) in members) ClientPaths[combination] = path;
        }
        if (first.Clicked is { } clicked) _clicks[id] = clicked;
        var (style, cases) = Styles(members);
        if (cases.Count > MaxCases) CasesOver = true;
        if (shape.Content is UiContent.Text { Value: UiText.Literal { Value: var text } }) _text += Encoding.UTF8.GetByteCount(text);
        _tracks += shape.Motion?.Tracks.Count ?? 0;
        _bindings += shape.Bindings.Count;
        if (style[(int)StyleField.Backdrop] is not null || cases.Any(c => c.Style.Backdrop is not null) || shape.Hover?.Backdrop is not null || shape.Pressed?.Backdrop is not null)
            _backdrops++;
        return new UiNode
        {
            Id = new UiNodeId(id),
            Role = shape.Role,
            Edges = shape.Edges,
            EdgeBand = shape.EdgeBand,
            Content = shape.Content,
            Style = StyleFields.Style(style),
            Hover = shape.Hover,
            Pressed = shape.Pressed,
            Motion = shape.Motion,
            Animation = shape.Animation,
            Animations = shape.Animations,
            Bindings = shape.Bindings,
            Cases = [.. cases],
            Present = members.Count == present ? null : UiMask.Of([.. members.Select(m => m.Combination)]),
            Children = [.. Children(path, [.. members.Select(m => (m.Combination, (IReadOnlyList<BuiltNode>)m.Node.Children))], members.Count)],
        };
    }

    // The style the combinations share, each field's most common value (a tie: the value of the
    // highest combination; none when a combination leaves it unspecified, which a case cannot
    // undo), and the rest as cases, one for each other style, in the order of their combinations.
    // The combinations of one style are taken together first: a node has few styles and many
    // combinations.
    static (object?[] Style, List<UiCase> Cases) Styles(List<(int Combination, BuiltNode Node)> members)
    {
        var styles = new Dictionary<object?[], List<int>>(StyleComparer.Instance);
        var order = new List<object?[]>();
        foreach (var (combination, node) in members)
        {
            if (!styles.TryGetValue(node.Style, out var combinations))
            {
                styles[node.Style] = combinations = [];
                order.Add(node.Style);
            }
            combinations.Add(combination);
        }
        var style = StyleFields.Empty();
        var tally = new Dictionary<object, (int Count, int Highest)>();
        for (int f = 0; f < StyleFields.Count; f++)
        {
            if (order.Any(s => s[f] is null)) continue;
            tally.Clear();
            foreach (var of in order)
            {
                var combinations = styles[of];
                var (count, highest) = tally.GetValueOrDefault(of[f]!);
                tally[of[f]!] = (count + combinations.Count, Math.Max(highest, combinations[^1]));
            }
            style[f] = tally.MaxBy(t => (t.Value.Count, t.Value.Highest)).Key;
        }
        var cases = new List<(object?[] Fields, List<int> Combinations)>();
        foreach (var of in order)
        {
            var fields = StyleFields.Empty();
            for (int f = 0; f < StyleFields.Count; f++)
            {
                if (of[f] is { } value && !value.Equals(style[f])) fields[f] = value;
            }
            if (StyleFields.IsEmpty(fields)) continue;
            int at = cases.FindIndex(c => StyleFields.Same(c.Fields, fields));
            if (at < 0) cases.Add((fields, [.. styles[of]]));
            else cases[at].Combinations.AddRange(styles[of]);
        }
        return (style, [.. cases.Select(c => new UiCase(UiMask.Of([.. c.Combinations.Order()]), StyleFields.Style(c.Fields)!))]);
    }

    // An id of the node of `path` no other node of the tree has (FNV-1a; never 0): the hash of
    // its path, salted when another path has it, or when another node of the tree has its path
    // (a component's part and an element's child of one key and one parent's key, say).
    uint Id(string path)
    {
        for (int salt = 0; ; salt++)
        {
            uint hash = 2166136261;
            foreach (byte b in Encoding.UTF8.GetBytes(salt == 0 ? path : $"{path}#{salt}"))
            {
                hash ^= b;
                hash *= 16777619;
            }
            if (hash == 0) hash = 1;
            if (_ids.TryAdd(hash, path)) return hash;
        }
    }

    // One order of the segments that agrees with each sequence's, or null when none does: each
    // segment after those that come before it somewhere, the earliest seen first.
    static List<string>? Order(List<List<string>> sequences)
    {
        var seen = new List<string>();
        var index = new Dictionary<string, int>();
        foreach (var segment in sequences.SelectMany(s => s))
        {
            if (index.TryAdd(segment, seen.Count)) seen.Add(segment);
        }
        var before = seen.ToDictionary(s => s, _ => new HashSet<string>());
        foreach (var sequence in sequences)
        {
            for (int i = 1; i < sequence.Count; i++) before[sequence[i]].Add(sequence[i - 1]);
        }
        var order = new List<string>();
        var placed = new HashSet<string>();
        while (order.Count < seen.Count)
        {
            var next = seen.FirstOrDefault(s => !placed.Contains(s) && before[s].All(placed.Contains));
            if (next is null) return null;
            order.Add(next);
            placed.Add(next);
        }
        return order;
    }
}
