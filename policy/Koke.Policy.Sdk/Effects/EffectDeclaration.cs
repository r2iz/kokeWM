// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// An effect as the SDK declares it to kokeWM (<see cref="Command.DeclareEffect"/>): what its
/// Build recorded, for each combination of the facts it reads, as kokeWM's intermediate form
/// (KIR1). <see cref="Of"/> records one; <see cref="PolicyBuilder.Effects"/> does it for a
/// policy's effects.
/// </summary>
public sealed class EffectDeclaration
{
    internal EffectDeclaration(EffectBodyDecl body, EffectId? fallback)
    {
        Body = body;
        Fallback = fallback;
    }

    internal EffectBodyDecl Body { get; }

    internal EffectId? Fallback { get; }

    /// <summary>
    /// The declaration of <paramref name="effect"/>, whose <see cref="WindowEffect.Fallback"/> is
    /// <paramref name="fallback"/> (null: none): its Build run for each combination of the facts it
    /// reads, twice, to see that it gives the same.
    /// </summary>
    /// <exception cref="EffectException">Build cannot be recorded (it throws, reads a symbolic value as a C# one, gives another effect when run again), or the effect is past a cap of the contract.</exception>
    public static EffectDeclaration Of(WindowEffect effect, EffectId? fallback = null)
    {
        ArgumentNullException.ThrowIfNull(effect);
        return new(EffectRecorder.Record(effect), fallback);
    }
}

/// <summary>An effect's body as the contract's EffectBody has it (wire values for the kinds, atoms and input).</summary>
sealed record EffectBodyDecl(
    UiList<EffectKinds> Kinds,
    UiList<EffectAtomKind> Atoms,
    UiList<EffectCaseDecl> Cases,
    EffectInput Input,
    float Reach,
    UiList<EffectBindingDecl> Bindings)
{
    public bool DefaultPackage { get; init; }

    public Effect? StandsFor { get; init; }

    /// <summary>The shader it draws with; null: none.</summary>
    public EffectShaderDecl? Shader { get; init; }
}

/// <summary>An effect's shader as the contract's EffectShader has it.</summary>
sealed record EffectShaderDecl(Shaders.ShaderKey Key, UiList<float> Params, EffectSecond? Second);

/// <summary>One combination of the atoms (bit i: atom i holds): its programs, its driven values and the frame's outputs.</summary>
sealed record EffectCaseDecl(uint Mask, IrProgramDecl Start, UiList<EffectValueDecl> Values, IrProgramDecl Frame, UiList<EffectOutputField> Outputs);

/// <summary>A KIR1 program and what its inputs are, in order.</summary>
sealed record IrProgramDecl(UiList<byte> Code, UiList<IrInput> Inputs);

/// <summary>An input of a program (the contract's IrSymbol).</summary>
abstract record IrInput
{
    public sealed record Start(EffectSymbolCode Symbol) : IrInput;

    public sealed record Frame(FrameSymbolCode Symbol) : IrInput;

    public sealed record Driven(uint Place) : IrInput;

    public sealed record Config(string Path) : IrInput;

    public sealed record StartOutput(uint Place) : IrInput;

    /// <summary>A simulation entry's input (the contract's SimulationSymbol).</summary>
    public sealed record Simulation(Simulations.SimulationSymbolCode Symbol) : IrInput;

    /// <summary>An overview program's input (the contract's OverviewSymbol).</summary>
    public sealed record Overview(Sdk.Overview.OverviewSymbolCode Symbol) : IrInput;

    /// <summary>An overview mode's driven value (the contract's overview_value): the mode's values by place, then the item's.</summary>
    public sealed record OverviewValue(uint Place) : IrInput;
}

/// <summary>A driven value: its channel and the places of its start outputs.</summary>
sealed record EffectValueDecl(EffectProp Prop, uint From, uint To, uint? Velocity, EffectMotionDecl Motion);

/// <summary>How a driven value moves (the contract's EffectValue.motion).</summary>
abstract record EffectMotionDecl
{
    public sealed record Animation(UiAnimation Value) : EffectMotionDecl;

    public sealed record FromConfig(string Path) : EffectMotionDecl;

    public sealed record FromTrigger(UiAnimation Otherwise) : EffectMotionDecl;

    public sealed record Segments(UiList<EffectSegmentDecl> Steps) : EffectMotionDecl;
}

/// <summary>One segment, its target a start output's place.</summary>
sealed record EffectSegmentDecl(uint DelayMs, uint DurationMs, uint To, Curve? Curve);

/// <summary>A continuing effect's binding of a channel to the window's drag or resize.</summary>
sealed record EffectBindingDecl(EffectProp Prop, UiInteraction Source, UiInputComponent Component, UiList<UiStage> Stages);

/// <summary>A field of the window's look a frame program gives (the contract's EffectOutput, by its value).</summary>
enum EffectOutputField
{
    DrawnLeft = 1,
    DrawnTop = 2,
    DrawnRight = 3,
    DrawnBottom = 4,
    Alpha = 5,
    Rotation = 6,
    Squeeze = 7,
    Crossfade = 8,
    ShaderParam = 9,
}
