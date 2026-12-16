// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Defaults;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// A simulation as the SDK declares it (m7-stage4-freeze 1.3; S3): its translated programs, the
/// mesh it names by its state's fields (16 control points' x and y slots, their velocities'
/// slots and their unit), its reach and settle time, checked against the contract's caps before
/// anything is sent.
/// </summary>
public class SimulationDeclarationTests
{
    /// <summary>The default package's Wobbly: 64 f64 slots (positions, then velocities) and its anchor, eight entries, Compiz's velocity unit.</summary>
    [Fact]
    public void TheWobblysMeshIsItsPositionAndVelocitySlotsByName()
    {
        var declared = SimulationDeclaration.Of(new Wobbly());
        Assert.Equal((64u, 1u), (declared.F64Slots, declared.I32Slots));
        Assert.Equal(Enumerable.Range(0, 32).Select(n => (uint)n), declared.Position);
        Assert.Equal(Enumerable.Range(32, 32).Select(n => (uint)n), declared.Velocity);
        Assert.Equal(1 / 0.015, declared.VelocityUnit);
        Assert.Equal(["drag", "grab", "init", "jump", "release", "resize", "scale", "step"], declared.Entries.Keys.Order(StringComparer.Ordinal));
        Assert.Equal(2048f, declared.Reach);
        Assert.Null(declared.SettleMs);
        Assert.True(declared.DefaultPackage);
    }

    public struct Pair
    {
        public double X;
        public double Y;
    }

    public sealed class Bare : WindowSimulation<Pair>;

    public sealed class Named : WindowSimulation<Pair>;

    public sealed class Wide : WindowSimulation<Pair>;

    // A state of the slots `names` (all f64), with the four required entries empty.
    static void Register<T>(params string[] names)
    {
        var payload = new SimulationProgramTests.Payload(names, [.. names.Select(_ => 0)], []);
        foreach (var entry in new[] { "init", "step", "grab", "release" }) payload.Entry(entry, [], []);
        SimulationPrograms.Register(typeof(T), payload.Text());
    }

    static string[] Mesh(string positions, string velocities) =>
    [
        .. Enumerable.Range(0, 16).SelectMany(n => new[] { $"{positions}[{n}].X", $"{positions}[{n}].Y" }),
        .. Enumerable.Range(0, 16).SelectMany(n => new[] { $"{velocities}[{n}].X", $"{velocities}[{n}].Y" }),
    ];

    /// <summary>A simulation that names no mesh, or a field its state does not have, cannot be declared: the SDK says which slot it looked for.</summary>
    [Fact]
    public void ASimulationOfNoMeshOrOfAFieldItsStateLacksIsNotDeclared()
    {
        Register<Bare>(Mesh("P", "V"));
        var none = Assert.Throws<SimulationException>(() => SimulationDeclaration.Of(new Bare()));
        Assert.Contains("Mesh", none.Message);
        Register<Named>(Mesh("P", "V"));
        var missing = Assert.Throws<SimulationException>(() => SimulationDeclaration.Of(new Named { Mesh = new SimulationMesh("P", "Speed") }));
        Assert.Contains("Speed[0].X", missing.Message);
        var taken = SimulationDeclaration.Of(new Named { Mesh = new SimulationMesh("V", "P") });
        Assert.Equal(32u, taken.Position[0]);
        Assert.Equal(0u, taken.Velocity[0]);
        Assert.Equal(1.0, taken.VelocityUnit);
    }

    /// <summary>The caps the SDK can hold to before sending (m7-stage4-freeze 1.7): reach 0 to 2048 (U3, J-6424), a finite velocity unit above 0, settle_ms at most 3000.</summary>
    [Fact]
    public void TheSdkHoldsTheReachTheVelocityUnitAndTheSettleTimeToTheContract()
    {
        Register<Wide>(Mesh("P", "V"));
        var mesh = new SimulationMesh("P", "V");
        Assert.Equal(0f, SimulationDeclaration.Of(new Wide { Mesh = mesh, Reach = 0 }).Reach);
        Assert.Equal(160f, SimulationDeclaration.Of(new Wide { Mesh = mesh, Reach = 160 }).Reach);
        Assert.Equal(2048f, SimulationDeclaration.Of(new Wide { Mesh = mesh, Reach = 2048 }).Reach);
        Assert.Equal(3000u, SimulationDeclaration.Of(new Wide { Mesh = mesh, SettleMs = 3000 }).SettleMs);
        foreach (double reach in new[] { -1, 2048.5, double.NaN, double.PositiveInfinity })
            Assert.Throws<SimulationException>(() => SimulationDeclaration.Of(new Wide { Mesh = mesh, Reach = reach }));
        foreach (double unit in new[] { 0, -2, double.NaN, double.PositiveInfinity })
            Assert.Throws<SimulationException>(() => SimulationDeclaration.Of(new Wide { Mesh = mesh with { VelocityUnit = unit } }));
        Assert.Throws<SimulationException>(() => SimulationDeclaration.Of(new Wide { Mesh = mesh, SettleMs = 3001 }));
    }

    /// <summary>A state of more than 1024 slots is refused when its programs are replayed (the freeze table 1.7), before a mesh is looked for.</summary>
    [Fact]
    public void AStateOfMoreThan1024SlotsIsNotDeclared()
    {
        Register<TooMany>([.. Mesh("P", "V"), .. Enumerable.Range(0, 1024 - 63).Select(n => $"Extra[{n}]")]);
        var refused = Assert.Throws<SimulationException>(() => SimulationDeclaration.Of(new TooMany { Mesh = new SimulationMesh("P", "V") }));
        Assert.Contains("1025 slots", refused.Message);
    }

    public sealed class TooMany : WindowSimulation<Pair>;
}
