// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Simulations;

/// <summary>
/// What a simulation's entry reads (the freeze table 1.3's SimulationSymbol, ADR-032 decision
/// 14): the rest rectangle, the grab point and the pointer, the pointer's velocity, the step and
/// the output's scale, and config.toml's numbers by their paths (<see cref="Config"/>). kokeWM
/// gives them; the C# bodies only run in the SDK's tests.
/// </summary>
public struct SimulationInput
{
    /// <summary>Where the window rests, global logical px.</summary>
    public Edges Rest;

    /// <summary>The grab point, global logical px.</summary>
    public Vec2 Anchor;

    /// <summary>The pointer, global logical px.</summary>
    public Vec2 Pointer;

    /// <summary>The pointer's velocity, logical px/s.</summary>
    public Vec2 PointerVelocity;

    /// <summary>The step, s (1/240).</summary>
    public double Dt;

    /// <summary>The output's scale.</summary>
    public double Scale;

    // What Config gives when the C# body runs (the tests' reference); kokeWM gives its own.
    internal IReadOnlyDictionary<string, double>? ConfigValues;

    /// <summary>
    /// The config.toml number at <paramref name="path"/> (<c>"effects.wobbly.spring_k"</c>), which
    /// kokeWM resolves (m7-plan 12.9 (b)); the path is a string constant.
    /// </summary>
    /// <exception cref="InvalidOperationException">The C# body runs outside the SDK's tests, which give the values.</exception>
    public readonly double Config(string path) =>
        ConfigValues is { } values && values.TryGetValue(path, out double value)
            ? value
            : throw new InvalidOperationException($"config value {path} is kokeWM's: a simulation's C# runs only as kokeWM's translated program");
}
