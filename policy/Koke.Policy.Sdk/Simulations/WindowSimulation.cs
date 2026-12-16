// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Simulations;

/// <summary>
/// What every window simulation says of itself beside its entries (stage 4; m7-plan 4.5,
/// m7-stage4-freeze 1.3): where the mesh kokeWM draws is in its state (<see cref="Mesh"/>), how
/// far its control points may leave the rest rectangle (<see cref="Reach"/>) and how long it may
/// take to rest after a release (<see cref="SettleMs"/>). A simulation derives from
/// <see cref="WindowSimulation{TState}"/>; a policy's rules choose it for windows
/// (<see cref="PolicyBuilder.SimulationRules"/>).
/// </summary>
public abstract class WindowSimulation
{
    private protected WindowSimulation()
    {
    }

    /// <summary>Where the mesh is in the state: null, the simulation cannot be declared.</summary>
    public SimulationMesh? Mesh { get; init; }

    /// <summary>
    /// How far, logical px 0 to <see cref="SimulationDeclaration.MaxReach"/>, the control points may
    /// leave the rest rectangle: kokeWM keeps them within it and damages that much. The most by
    /// default.
    /// </summary>
    public double Reach { get; init; } = SimulationDeclaration.MaxReach;

    /// <summary>The most sim time, ms, from a release to rest, at most (and null:) <see cref="SimulationDeclaration.MaxSettleMs"/>: kokeWM then puts the window at rest.</summary>
    public uint? SettleMs { get; init; }

    /// <summary>Whether it is the default package's (m7-plan 4.8).</summary>
    internal bool DefaultPackage { get; init; }

    /// <summary>The translated programs (<see cref="SimulationPrograms"/>).</summary>
    /// <exception cref="SimulationException">The simulation's compile ran no translator, or its programs are past kokeWM's caps.</exception>
    internal SimulationProgramSet Programs => SimulationPrograms.Of(GetType());
}

/// <summary>
/// A window simulation (m7-plan 4.5, ADR-032 decision 14), such as the wobbly windows' springs:
/// its state, <typeparamref name="TState"/> (a struct of doubles, ints, bools, <see cref="Vec2"/>
/// and <see cref="Edges"/>, structs and inline arrays of them, at most 1024 slots), and the
/// entries kokeWM runs on it. kokeWM never runs this C#: the translator (Koke.Policy.Translate,
/// a source generator of kokeWM's compile) turns each entry into KIR1, kokeWM's loop-free
/// intermediate form, or refuses it with a KOKE7xxx error at its line. An entry is restricted C#:
/// constant <c>for</c> loops, <c>if</c> and <c>?:</c>, its own static and struct methods, the
/// SDK's types and <see cref="Math"/>'s functions of the translator's table, no allocation,
/// strings, exceptions, recursion or other loops.
/// </summary>
/// <typeparam name="TState">What the simulation keeps from step to step.</typeparam>
public abstract class WindowSimulation<TState> : WindowSimulation
    where TState : struct
{
    /// <summary>Sets the state up on the rest rectangle (the window starts to move, a forced rest, a jump left out).</summary>
    protected virtual void Init(ref TState state, in SimulationInput input)
    {
    }

    /// <summary>One step of <see cref="SimulationInput.Dt"/> (1/240 s).</summary>
    protected virtual void Step(ref TState state, in SimulationInput input)
    {
    }

    /// <summary>The window is grabbed at <see cref="SimulationInput.Anchor"/>.</summary>
    protected virtual void Grab(ref TState state, in SimulationInput input)
    {
    }

    /// <summary>The grabbed window follows the pointer (left out: kokeWM only updates the inputs).</summary>
    protected virtual void Drag(ref TState state, in SimulationInput input)
    {
    }

    /// <summary>The window is let go.</summary>
    protected virtual void Release(ref TState state, in SimulationInput input)
    {
    }

    /// <summary>The rest rectangle changed size (left out: kokeWM only updates the inputs).</summary>
    protected virtual void Resize(ref TState state, in SimulationInput input)
    {
    }

    /// <summary>The output's scale changed (left out: kokeWM only updates the inputs).</summary>
    protected virtual void Scale(ref TState state, in SimulationInput input)
    {
    }

    /// <summary>
    /// A forced rest after a jump of the simulation clock or a catch-up past kokeWM's step cap or
    /// CPU budget: the state as it is (not cleared), the inputs the current ones (the rest
    /// rectangle may be unchanged). kokeWM draws the window at rest on its rest rectangle but
    /// writes nothing of the state: Jump puts the mesh's positions there and its velocities at 0.
    /// A window the pointer holds stays grabbed as it was (its anchor and pointer inputs kept,
    /// <see cref="Grab"/> not run again) and steps on from the state Jump leaves, so Jump keeps
    /// what the grab set (such as which point is held). Left out: kokeWM clears the state, runs
    /// <see cref="Init"/>, and grabs a held window again where the pointer is
    /// (<see cref="Grab"/>). Other forced rests (settle time, a value not finite) run
    /// <see cref="Init"/>.
    /// </summary>
    protected virtual void Jump(ref TState state, in SimulationInput input)
    {
    }

    /// <summary>Runs entry <paramref name="entry"/>'s C# (the reference the SDK's tests hold the translated programs to).</summary>
    internal void Run(string entry, ref TState state, in SimulationInput input)
    {
        switch (entry)
        {
            case "init": Init(ref state, in input); break;
            case "step": Step(ref state, in input); break;
            case "grab": Grab(ref state, in input); break;
            case "drag": Drag(ref state, in input); break;
            case "release": Release(ref state, in input); break;
            case "resize": Resize(ref state, in input); break;
            case "scale": Scale(ref state, in input); break;
            case "jump": Jump(ref state, in input); break;
            default: throw new ArgumentOutOfRangeException(nameof(entry), entry, "no entry of a simulation");
        }
    }
}
