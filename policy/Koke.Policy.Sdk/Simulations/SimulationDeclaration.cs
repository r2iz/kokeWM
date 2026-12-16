// SPDX-License-Identifier: MIT
using System.Text;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Sdk.Simulations;

/// <summary>Identifies a simulation the policy declares (stage 4): <see cref="PolicyBuilder.SimulationRules"/> numbers them 1 on, in the order its rules first name them.</summary>
public readonly record struct SimulationId(uint Value);

/// <summary>
/// Where a simulation's mesh is in its state (m7-stage4-freeze 1.3's SimulationMesh): the state's
/// field <paramref name="Positions"/> holds the 16 control points of the bicubic patch kokeWM draws,
/// row by row from the top-left, each a <see cref="Vec2"/> (global logical px), and
/// <paramref name="Velocities"/> their velocities, in <see cref="VelocityUnit"/>s. kokeWM's rest rule
/// reads them: every point within 0.25 physical px of its rest place, moving at no more than
/// 1 physical px/s.
/// </summary>
/// <param name="Positions">The state's field of the positions: an inline array or a struct whose lanes are named <c>Positions[0].X</c> to <c>Positions[15].Y</c>.</param>
/// <param name="Velocities">The state's field of the velocities, named alike.</param>
public sealed record SimulationMesh(string Positions, string Velocities)
{
    /// <summary>Logical px/s per unit of a velocity (Compiz's model: px per 15 ms step, 1/0.015); finite and above 0. 1 by default.</summary>
    public double VelocityUnit { get; init; } = 1;
}

/// <summary>
/// A simulation as the SDK declares it to kokeWM (<see cref="Command.DeclareSimulation"/>): its
/// translated programs, its state's slots, where its mesh is in them, its reach and settle time.
/// <see cref="Of"/> makes one; <see cref="PolicyBuilder.SimulationRules"/> does it for the
/// simulations a policy's rules name.
/// </summary>
public sealed class SimulationDeclaration
{
    /// <summary>The farthest the control points may leave the rest rectangle, logical px (the freeze table 1.7; 2048 since U3, J-6424).</summary>
    public const double MaxReach = 2048;

    /// <summary>The most sim time from a release to rest, ms (the freeze table 1.7).</summary>
    public const uint MaxSettleMs = 3000;

    const int MeshPoints = 16;

    static readonly string[] Required = ["init", "step", "grab", "release"];

    SimulationDeclaration(SimulationProgramSet programs, uint[] position, uint[] velocity, double velocityUnit, float reach, uint? settleMs, bool defaultPackage)
    {
        F64Slots = (uint)programs.F64Slots;
        I32Slots = (uint)programs.I32Slots;
        SlotNames = programs.SlotNames;
        Entries = programs.Entries;
        Position = position;
        Velocity = velocity;
        VelocityUnit = velocityUnit;
        Reach = reach;
        SettleMs = settleMs;
        DefaultPackage = defaultPackage;
    }

    internal uint F64Slots { get; }

    internal uint I32Slots { get; }

    internal IReadOnlyList<string> SlotNames { get; }

    /// <summary>Each entry's program, by its name in the contract.</summary>
    internal IReadOnlyDictionary<string, IrProgramDecl> Entries { get; }

    /// <summary>The 32 slots of the positions: x0, y0, x1, y1, ...</summary>
    internal IReadOnlyList<uint> Position { get; }

    /// <summary>The 32 slots of the velocities, in the same order.</summary>
    internal IReadOnlyList<uint> Velocity { get; }

    internal double VelocityUnit { get; }

    internal float Reach { get; }

    internal uint? SettleMs { get; }

    internal bool DefaultPackage { get; }

    /// <summary>
    /// The declaration of <paramref name="simulation"/>: its translated programs and its mesh's
    /// slots, held to the caps of the contract the SDK can see before sending (a state of 1024
    /// slots, each program's code, inputs and weighted cost, the reach, the velocity unit, the
    /// settle time).
    /// </summary>
    /// <exception cref="SimulationException">
    /// Its compile ran no translator, a program or the state is past a cap of the contract, it names
    /// no mesh or a field its state does not hold, or its reach, velocity unit or settle time is
    /// outside the contract's.
    /// </exception>
    public static SimulationDeclaration Of(WindowSimulation simulation)
    {
        ArgumentNullException.ThrowIfNull(simulation);
        string name = simulation.GetType().Name;
        var programs = simulation.Programs;
        foreach (var entry in Required)
        {
            if (!programs.Entries.ContainsKey(entry)) throw new SimulationException($"{name} has no {entry} program");
        }
        if (simulation.Mesh is not { } mesh)
            throw new SimulationException($"{name} says no Mesh: where its 16 control points' positions and velocities are in its state");
        var position = Slots(name, programs, mesh.Positions);
        var velocity = Slots(name, programs, mesh.Velocities);
        if (position.Intersect(velocity).Any())
            throw new SimulationException($"{name}'s mesh has its positions and velocities in the same slots ({mesh.Positions}, {mesh.Velocities})");
        if (!double.IsFinite(mesh.VelocityUnit) || mesh.VelocityUnit <= 0)
            throw new SimulationException($"{name}'s mesh has a velocity unit of {mesh.VelocityUnit}: a finite number of px/s above 0");
        if (!double.IsFinite(simulation.Reach) || simulation.Reach < 0 || simulation.Reach > MaxReach)
            throw new SimulationException($"{name} has a reach of {simulation.Reach}: 0 to {MaxReach} logical px");
        if (simulation.SettleMs > MaxSettleMs)
            throw new SimulationException($"{name} settles in {simulation.SettleMs} ms: kokeWM takes at most {MaxSettleMs}");
        return new(programs, position, velocity, mesh.VelocityUnit, (float)simulation.Reach, simulation.SettleMs, simulation.DefaultPackage);
    }

    // The f64 slots of field's 16 points, x then y each.
    static uint[] Slots(string name, SimulationProgramSet programs, string field)
    {
        var slots = new uint[2 * MeshPoints];
        for (int n = 0; n < 2 * MeshPoints; n++)
        {
            string lane = $"{field}[{n / 2}].{(n % 2 == 0 ? "X" : "Y")}";
            int slot = programs.SlotNames.ToList().IndexOf(lane);
            if (slot < 0 || slot >= programs.F64Slots)
                throw new SimulationException($"{name}'s mesh names {lane}, which is no f64 slot of its state");
            slots[n] = (uint)slot;
        }
        return slots;
    }
}

/// <summary>
/// A rule of what a window does while it is moved or resized (stage 4; m7-stage4-freeze 1.3): the
/// first of a policy's rules that matches the window holds. It runs a simulation
/// (<see cref="Simulate"/>), a continuing effect (<see cref="Effect"/>: one of the policy's effects
/// of the kind <see cref="EffectKinds.Move"/>) or nothing (<see cref="Nothing"/>, which keeps later
/// rules from matching). A window no rule matches does not wobble.
/// </summary>
public sealed record SimulationRule
{
    /// <summary>The most bytes of a config path (kokeWM's name cap).</summary>
    const int MaxPath = 256;

    SimulationRule(WindowMatch? match, WindowSimulation? simulation, WindowEffect? effect)
    {
        Match = match;
        Simulation = simulation;
        ContinuingEffect = effect;
    }

    /// <summary>Windows that match <paramref name="match"/> (null: every window) run <paramref name="simulation"/>.</summary>
    public static SimulationRule Simulate(WindowSimulation simulation, WindowMatch? match = null)
    {
        ArgumentNullException.ThrowIfNull(simulation);
        return new(match, simulation, null);
    }

    /// <summary>Windows that match <paramref name="match"/> (null: every window) run <paramref name="effect"/>, a continuing effect the policy declares.</summary>
    public static SimulationRule Effect(WindowEffect effect, WindowMatch? match = null)
    {
        ArgumentNullException.ThrowIfNull(effect);
        return new(match, null, effect);
    }

    /// <summary>Windows that match <paramref name="match"/> (null: every window) do nothing, whatever later rules say.</summary>
    public static SimulationRule Nothing(WindowMatch? match = null) => new(match, null, null);

    /// <summary>Which windows; null: every window.</summary>
    public WindowMatch? Match { get; }

    /// <summary>The simulation they run; null: none.</summary>
    public WindowSimulation? Simulation { get; }

    /// <summary>The continuing effect they run; null: none.</summary>
    public WindowEffect? ContinuingEffect { get; }

    /// <summary>
    /// A config.toml bool by its path (<c>"effects.wobbly.enabled"</c>): while it reads false, kokeWM
    /// skips the rule (later rules may match), with or without a policy. Null: always on. kokeWM
    /// refuses the rules when it knows no bool of that path.
    /// </summary>
    /// <exception cref="ArgumentException">The path is empty or longer than kokeWM takes.</exception>
    public string? EnabledByConfig
    {
        get;
        init
        {
            if (value is not null && (value.Length == 0 || Encoding.UTF8.GetByteCount(value) > MaxPath))
                throw new ArgumentException($"a config path is 1 to {MaxPath} bytes", nameof(value));
            field = value;
        }
    }
}

/// <summary>A policy's simulation rules as the SDK declares them to kokeWM (<see cref="Command.SetSimulationRules"/>), their simulations and effects by id.</summary>
public sealed class SimulationRulesDeclaration
{
    internal SimulationRulesDeclaration(IReadOnlyList<SimulationRuleDecl> rules) => Rules = rules;

    internal IReadOnlyList<SimulationRuleDecl> Rules { get; }
}

/// <summary>A rule as the contract's SimulationRule has it: its choice by id (neither: nothing).</summary>
sealed record SimulationRuleDecl(WindowMatch? Match, SimulationId? Simulation, EffectId? Effect, string? EnabledByConfig);

/// <summary>
/// A policy's simulation rules (stage 4): the simulations they name, each declared (ids 1 on, in
/// the order the rules first name them), and the rules by ids, made when the policy is built and
/// declared when a session or generation opens, after the effects. kokeWM's refusals are logged.
/// </summary>
sealed class SimulationSet
{
    /// <summary>The kinds of events the set hears.</summary>
    public static readonly Type[] Heard = [typeof(Event.DeclarationsRefused)];

    /// <summary>The most simulations declared at once (DeclarationLimits.simulations at stage 4).</summary>
    public const int MaxSimulations = 8;

    /// <summary>The most rules (DeclarationLimits.simulation_rules at stage 4).</summary>
    public const int MaxRules = 256;

    readonly PolicyContext _context;
    readonly IReadOnlyList<Command> _opening;

    /// <exception cref="ArgumentException">A rule names an effect not among <paramref name="effects"/>, or one not of the kind Move, or the rules name more than 8 simulations.</exception>
    /// <exception cref="SimulationException">A simulation cannot be declared (<see cref="SimulationDeclaration.Of"/>).</exception>
    public SimulationSet(PolicyContext context, IReadOnlyList<SimulationRule> rules, IReadOnlyList<WindowEffect> effects)
    {
        _context = context;
        var simulations = new Dictionary<WindowSimulation, SimulationId>(ReferenceEqualityComparer.Instance);
        List<Command> declared = [];
        List<SimulationRuleDecl> decls = [];
        foreach (var rule in rules)
        {
            SimulationId? simulation = null;
            EffectId? effect = null;
            if (rule.Simulation is { } s)
            {
                if (!simulations.TryGetValue(s, out var id))
                {
                    if (simulations.Count == MaxSimulations)
                        throw new ArgumentException($"the rules name more than {MaxSimulations} simulations, kokeWM's most");
                    id = new SimulationId((uint)simulations.Count + 1);
                    simulations[s] = id;
                    declared.Add(new Command.DeclareSimulation(id, SimulationDeclaration.Of(s)));
                }
                simulation = id;
            }
            if (rule.ContinuingEffect is { } e)
            {
                int at = effects.TakeWhile(candidate => !ReferenceEquals(candidate, e)).Count();
                if (at == effects.Count) throw new ArgumentException($"a simulation rule names {e.GetType().Name}, which the policy does not declare (Effects)");
                if ((e.Kinds & EffectKinds.Move) == 0)
                    throw new ArgumentException($"a simulation rule names {e.GetType().Name}, which does not run while a window moves (EffectKinds.Move)");
                effect = new EffectId((uint)at + 1);
            }
            decls.Add(new SimulationRuleDecl(rule.Match, simulation, effect, rule.EnabledByConfig));
        }
        _opening = [.. declared, new Command.SetSimulationRules(new SimulationRulesDeclaration(decls))];
    }

    /// <summary>The commands a session or generation opens with: every simulation declared, then the rules.</summary>
    public IReadOnlyList<Command> Open(World world) => _opening;

    /// <summary>What <paramref name="e"/> tells of the simulations and their rules: kokeWM's refusals, logged.</summary>
    public void Handle(Changes changes, Event e)
    {
        if (e is not Event.DeclarationsRefused refused) return;
        foreach (var r in refused.Declarations)
        {
            if (r.Kind == DeclarationKind.Simulation)
                _context.Log.WriteLine($"kokeWM refused simulation {r.DeclaredId?.ToString() ?? "?"} of the policy's (command {r.Index} of its batch): {r.Detail}");
            else if (r.Kind == DeclarationKind.SimulationRule)
                _context.Log.WriteLine($"kokeWM refused the policy's simulation rules (rule {r.Index}): {r.Detail}");
        }
    }
}
