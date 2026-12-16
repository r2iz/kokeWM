// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk.Simulations;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

// The policy's simulations and their rules (stage 4; m7-stage4-freeze 1.3) as the contract's
// DeclareSimulation and SetSimulationRules: a forgotten simulation is its id alone, an entry the
// simulation left out is absent, and a rule's choice is its simulation, its effect or none.
static partial class WireMapping
{
    static W.DeclareSimulation ToWire(Sdk.Command.DeclareSimulation declare)
    {
        var wire = new W.DeclareSimulation { Id = new W.SimulationId { Value = declare.Id.Value } };
        if (declare.Simulation is not { } simulation) return wire;
        var body = new W.SimulationBody
        {
            F64Slots = simulation.F64Slots,
            I32Slots = simulation.I32Slots,
            Mesh = new W.SimulationMesh
            {
                Position = { simulation.Position },
                Velocity = { simulation.Velocity },
                VelocityUnit = simulation.VelocityUnit,
            },
            Reach = simulation.Reach,
        };
        if (simulation.SettleMs is { } settle) body.SettleMs = settle;
        foreach (var (entry, program) in simulation.Entries)
        {
            var wired = ToWire(program);
            switch (entry)
            {
                case "init": body.Init = wired; break;
                case "step": body.Step = wired; break;
                case "grab": body.Grab = wired; break;
                case "drag": body.Drag = wired; break;
                case "release": body.Release = wired; break;
                case "resize": body.Resize = wired; break;
                case "scale": body.Scale = wired; break;
                case "jump": body.Jump = wired; break;
                default: throw new ArgumentOutOfRangeException(nameof(declare), entry, "no entry of a simulation");
            }
        }
        wire.Body = body;
        wire.DefaultPackage = simulation.DefaultPackage;
        return wire;
    }

    static W.SetSimulationRules ToWire(Sdk.Command.SetSimulationRules rules) => new() { Rules = { rules.Rules.Rules.Select(ToWire) } };

    static W.SimulationRule ToWire(SimulationRuleDecl rule)
    {
        var wire = new W.SimulationRule
        {
            Match = rule.Match is { } match ? ToWire(match) : null,
            EnabledByConfig = rule.EnabledByConfig ?? "",
        };
        if (rule.Simulation is { } simulation) wire.Simulation = new W.SimulationId { Value = simulation.Value };
        else if (rule.Effect is { } effect) wire.Effect = ToWire(effect);
        else wire.None = new W.Empty();
        return wire;
    }
}
