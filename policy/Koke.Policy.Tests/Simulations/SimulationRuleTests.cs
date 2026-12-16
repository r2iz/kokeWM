// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// A policy's simulation rules (m7-stage4-freeze 1.3; S3): what a window does while it is moved
/// or resized, the first rule that matches (a simulation, a continuing effect or nothing),
/// declared on a connection of stage 4 with the simulations the rules name (ids 1 on in the
/// order the rules first name them) after the effects, as DeclareSimulation and
/// SetSimulationRules; an effect a rule names is one the policy declares, of the kind Move.
/// </summary>
public class SimulationRuleTests
{
    static PolicyContext Stage(uint version, TextWriter? log = null) =>
        new() { ProtocolVersion = version, Log = log ?? TextWriter.Null };

    static IReadOnlyList<Command> Opening(IPolicy policy) => policy.Connected(new World());

    static readonly WindowMatch Mpv = new() { AppId = "mpv" };

    /// <summary>A continuing effect of the kind Move (and one of another kind, which a rule may not name).</summary>
    sealed class Tilt(EffectKinds kinds) : WindowEffect(kinds)
    {
        protected override EffectSpec Build(EffectContext e)
        {
            var alpha = new EffectValue(EffectProp.Opacity, 1.0, 1.0);
            return new EffectSpec { Values = { alpha }, Opacity = alpha.Current };
        }
    }

    [Fact]
    public void RulesDeclareTheSimulationsTheyNameAfterTheEffectsAndThenThemselves()
    {
        var wobbly = new Wobbly();
        var tilt = new Tilt(EffectKinds.Move);
        var policy = new PolicyBuilder(Stage(4))
            .Effects(tilt)
            .SimulationRules(
                SimulationRule.Nothing(Mpv),
                SimulationRule.Effect(tilt, new WindowMatch { AppId = "foot" }),
                SimulationRule.Simulate(wobbly) with { EnabledByConfig = "effects.wobbly.enabled" },
                SimulationRule.Simulate(wobbly))
            .Build();
        var opening = Opening(policy);
        Assert.IsType<Command.DeclareEffect>(opening[0]);
        var declared = Assert.IsType<Command.DeclareSimulation>(opening[1]);
        Assert.Equal(new SimulationId(1), declared.Id);
        Assert.True(declared.Simulation!.DefaultPackage);
        var rules = Assert.IsType<Command.SetSimulationRules>(opening[2]).Rules.Rules;
        Assert.Equal(3, opening.Count);
        Assert.Equal(4, rules.Count);
        Assert.Equal((Mpv, (SimulationId?)null, (EffectId?)null, (string?)null), (rules[0].Match, rules[0].Simulation, rules[0].Effect, rules[0].EnabledByConfig));
        Assert.Equal(new EffectId(1), rules[1].Effect);
        Assert.Equal((new SimulationId(1), "effects.wobbly.enabled"), (rules[2].Simulation, rules[2].EnabledByConfig));
        Assert.Equal((new SimulationId(1), (string?)null, (WindowMatch?)null), (rules[3].Simulation, rules[3].EnabledByConfig, rules[3].Match));
    }

    [Fact]
    public void ARuleNamesAnEffectThePolicyDeclaresOfTheKindMove()
    {
        var notMove = new Tilt(EffectKinds.Open);
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(4)).Effects(notMove).SimulationRules(SimulationRule.Effect(notMove)).Build());
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(4)).SimulationRules(SimulationRule.Effect(new Tilt(EffectKinds.Move))).Build());
    }

    [Fact]
    public void TheSdkHoldsTheRulesToTheContractsCaps()
    {
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(4)).SimulationRules());
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(4)).SimulationRules([.. Enumerable.Repeat(SimulationRule.Nothing(), 257)]));
        new PolicyBuilder(Stage(4)).SimulationRules([.. Enumerable.Repeat(SimulationRule.Nothing(), 256)]).Build();
        var nine = Enumerable.Range(0, 9).Select(_ => SimulationRule.Simulate(new Wobbly())).ToArray();
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(4)).SimulationRules(nine));
        Assert.Throws<ArgumentException>(() => SimulationRule.Nothing() with { EnabledByConfig = "" });
        Assert.Throws<ArgumentException>(() => SimulationRule.Nothing() with { EnabledByConfig = new string('x', 257) });
        var once = new PolicyBuilder(Stage(4)).SimulationRules(SimulationRule.Nothing());
        Assert.Throws<InvalidOperationException>(() => once.SimulationRules(SimulationRule.Nothing()));
    }

    /// <summary>Before stage 4 nothing of them is declared, and the log says so once.</summary>
    [Fact]
    public void BeforeStage4TheRulesAreNotDeclared()
    {
        foreach (uint version in new uint[] { 2, 3 })
        {
            var log = new StringWriter();
            var policy = new PolicyBuilder(Stage(version, log)).SimulationRules(SimulationRule.Simulate(new Wobbly())).Build();
            Assert.DoesNotContain(Opening(policy), c => c is Command.DeclareSimulation or Command.SetSimulationRules);
            Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries), l => l.Contains("simulation"));
        }
    }

    /// <summary>kokeWM's refusals of them are logged by kind and place.</summary>
    [Fact]
    public void KokeWmsRefusalsOfThemAreLogged()
    {
        var log = new StringWriter();
        var policy = new PolicyBuilder(Stage(4, log)).SimulationRules(SimulationRule.Simulate(new Wobbly())).Build();
        policy.Notify(new World(), new Event.DeclarationsRefused(
        [
            new RefusedDeclaration(DeclarationKind.Simulation, 3, "a velocity unit of -1") { DeclaredId = 1 },
            new RefusedDeclaration(DeclarationKind.SimulationRule, 0, "no config value \"effects.wobbly.on\""),
        ]));
        var lines = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        Assert.Contains(lines, l => l.Contains("simulation 1") && l.Contains("velocity unit"));
        Assert.Contains(lines, l => l.Contains("rule 0") && l.Contains("effects.wobbly.on"));
    }
}
