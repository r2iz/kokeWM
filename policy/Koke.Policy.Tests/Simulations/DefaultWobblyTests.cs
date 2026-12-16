// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Defaults;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Simulations;
using Koke.Policy.Wire;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// The default package's Wobbly (m7-plan S4, J-5555, J-5685): declared with its rule (every
/// window wobbles while config.toml's <c>effects.wobbly.enabled</c> holds) by every
/// PolicyBuilder on a connection of stage 4 after the policy's own rules, unless the policy opts
/// out; never on stage 2 or 3. A stage-4 connection's opening sends it as the wire fixture
/// <c>simulation-default</c> says (KOKE_REGEN=1 writes it), right after <c>effects-default</c>'s
/// commands.
/// </summary>
public class DefaultWobblyTests
{
    static GenerationalPolicy Serving(Func<PolicyContext, IPolicy> create) =>
        new(create, new GenerationLoader(), null, new ManualClock(), TextWriter.Null, "host", defaultPackage: DefaultEffects.Package);

    static List<W.Command> Opening(Func<PolicyContext, IPolicy> create, uint version) =>
        Assert.Single(Serving(create).Start(version, null)).Commands.Commands_.ToList();

    static bool OfSimulations(W.Command c) =>
        c.KindCase is W.Command.KindOneofCase.DeclareSimulation or W.Command.KindOneofCase.SetSimulationRules;

    [Fact]
    public void TheDefaultPackageDeclaresTheWobblyAndItsRuleOnStage4AfterItsEffects()
    {
        var opening = Opening(c => new PolicyBuilder(c).Build(), 4);
        var tail = opening.SkipWhile(c => !OfSimulations(c)).TakeWhile(OfSimulations).ToList();
        Assert.Equal(2, tail.Count);
        Assert.All(opening.TakeWhile(c => !OfSimulations(c)), c => Assert.False(OfSimulations(c)));
        var declared = tail[0].DeclareSimulation;
        Assert.Equal(1u, declared.Id.Value);
        Assert.True(declared.DefaultPackage);
        var body = declared.Body;
        Assert.Equal((64u, 1u), (body.F64Slots, body.I32Slots));
        Assert.Equal(Enumerable.Range(0, 32).Select(n => (uint)n), body.Mesh.Position);
        Assert.Equal(Enumerable.Range(32, 32).Select(n => (uint)n), body.Mesh.Velocity);
        Assert.Equal(1 / 0.015, body.Mesh.VelocityUnit);
        W.IrProgram?[] programs = [body.Init, body.Step, body.Grab, body.Drag, body.Release, body.Resize, body.Scale, body.Jump];
        Assert.All(programs, p => Assert.False(p is null || p.Code.IsEmpty));
        Assert.Equal(2048f, body.Reach);
        Assert.False(body.HasSettleMs);
        var step = body.Step.Inputs.Where(i => i.KindCase == W.IrSymbol.KindOneofCase.Config).Select(i => i.Config);
        Assert.Equal(["effects.wobbly.friction", "effects.wobbly.spring_k"], step.Order(StringComparer.Ordinal));
        var rule = Assert.Single(tail[1].SetSimulationRules.Rules);
        Assert.Equal(W.SimulationRule.KindOneofCase.Simulation, rule.KindCase);
        Assert.Equal(1u, rule.Simulation.Value);
        Assert.Null(rule.Match);
        Assert.Equal("effects.wobbly.enabled", rule.EnabledByConfig);
    }

    [Fact]
    public void APolicyThatOptsOutDeclaresNoWobbly()
    {
        var opening = Opening(c => new PolicyBuilder(c).WithoutDefaultPackage().Build(), 4);
        Assert.DoesNotContain(opening, OfSimulations);
    }

    [Fact]
    public void AConnectionOfStage3OrEarlierDeclaresNoWobbly()
    {
        foreach (uint version in new uint[] { 2, 3 })
            Assert.DoesNotContain(Opening(c => new PolicyBuilder(c).Build(), version), OfSimulations);
    }

    /// <summary>The policy's own rules come first; the default package's rule after them catches every window they leave.</summary>
    [Fact]
    public void ThePolicysRulesComeFirstAndTheDefaultPackagesAfterThem()
    {
        var opening = Opening(c => new PolicyBuilder(c).SimulationRules(SimulationRule.Nothing(new WindowMatch { AppId = "mpv" })).Build(), 4);
        var rules = opening.Single(c => c.KindCase == W.Command.KindOneofCase.SetSimulationRules).SetSimulationRules.Rules;
        Assert.Equal(2, rules.Count);
        Assert.Equal(("mpv", W.SimulationRule.KindOneofCase.None_), (rules[0].Match.AppId, rules[0].KindCase));
        Assert.Equal((1u, "effects.wobbly.enabled"), (rules[1].Simulation.Value, rules[1].EnabledByConfig));
    }

    /// <summary>A policy that names the default package's Wobbly itself (to choose its windows) declares it once, without the default package's rule.</summary>
    [Fact]
    public void APolicyThatNamesTheWobblyItselfDeclaresItOnce()
    {
        var opening = Opening(c => new PolicyBuilder(c).SimulationRules(SimulationRule.Simulate(new Wobbly(), new WindowMatch { AppId = "foot" })).Build(), 4);
        Assert.Single(opening, c => c.KindCase == W.Command.KindOneofCase.DeclareSimulation);
        var rule = Assert.Single(opening.Single(c => c.KindCase == W.Command.KindOneofCase.SetSimulationRules).SetSimulationRules.Rules);
        Assert.Equal("foot", rule.Match.AppId);
    }

    // --- The seam: the wire fixture simulation-default. ---

    static bool Regenerating => Environment.GetEnvironmentVariable("KOKE_REGEN") == "1";

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    const string About =
        "Added by S3 and S4 (WIRE): kokeWM's default package's Wobbly (Koke.Policy.Defaults' Wobbly: Compiz's 4x4 springs as koke_anim has them, its eight entries translated to KIR1, " +
        "the mesh of its positions and velocities in Compiz's unit, reach 2048) and its rule (every window, while config.toml's effects.wobbly.enabled holds) as a connection of stage 4 sends them: " +
        "the DeclareSimulation and SetSimulationRules of the host's opening batch of a policy that declares nothing of its own, which come right after effects-default's commands in that batch. " +
        "Koke.Policy.Tests' DefaultWobblyTests writes it and fails when it is stale; koke-policy reads it (its shape is taken, nothing refused), and kokeWM's tests may run its programs.";

    const string Expect = """
        [
          {
           "read": "commands",
           "refused": [],
           "rejected": [],
           "simulations": [
            {"declare": 1, "f64_slots": 64, "i32_slots": 1, "entries": ["init", "step", "grab", "drag", "release", "resize", "scale", "jump"], "velocity_unit": 66.66666666666667, "reach": 2048.0, "settle_ms": null, "default_package": true},
            {"rules": 1}
           ]
          }
         ]
        """;

    static string Fixture(string name) => Path.GetFullPath(Path.Combine(Here(), "..", "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier4", name));

    static List<W.FromPolicy> Read(string name) =>
        [.. JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", name)))!["frames"]!.AsArray()
            .Select(f => JsonParser.Default.Parse<W.FromPolicy>(f!.ToJsonString()))];

    [Fact]
    public void TheDefaultPackagesWobblyAsAStage4ConnectionSendsItIsTheWireFixture()
    {
        var opening = Opening(c => new PolicyBuilder(c).Build(), 4);
        var made = new W.FromPolicy { Commands = new W.Commands { Commands_ = { opening.Where(OfSimulations) } } };
        if (Regenerating)
        {
            var written = new JsonObject
            {
                ["about"] = About,
                ["direction"] = "from_policy",
                ["version"] = 4,
                ["frames"] = new JsonArray(JsonNode.Parse(JsonFormatter.Default.Format(made))),
                ["expect"] = JsonNode.Parse(Expect),
            };
            var options = new JsonSerializerOptions { WriteIndented = true, IndentSize = 1, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
            File.WriteAllText(Fixture("simulation-default.json"), written.ToJsonString(options) + "\n");
        }
        var fixture = JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", "simulation-default.json")))!;
        Assert.Equal([made], Read("simulation-default.json"));
        Assert.True(JsonNode.DeepEquals(JsonNode.Parse(Expect), fixture["expect"]), "the expectation is the test's");
        Assert.InRange(made.CalculateSize(), 1, Frames.DefaultMaxFrame);
    }

    /// <summary>
    /// The three fixtures of the default package are one opening batch: effects-default's
    /// commands (the reset, the groups, the six effects), then simulation-default's, then
    /// overview-default's four modes (O4's stage 3 puts them on the product path).
    /// </summary>
    [Fact]
    public void TheOpeningBatchIsEffectsThenSimulationsThenOverviewDefaults()
    {
        var opening = Opening(c => new PolicyBuilder(c).Build(), 4);
        var effects = Assert.Single(Read("effects-default.json")).Commands.Commands_;
        var simulations = Assert.Single(Read("simulation-default.json")).Commands.Commands_;
        var overviews = Assert.Single(Read("overview-default.json")).Commands.Commands_;
        Assert.Equal([.. effects, .. simulations, .. overviews], opening);
    }
}
