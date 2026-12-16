// SPDX-License-Identifier: GPL-3.0-or-later
using System.Numerics;
using Google.Protobuf;
using Koke.Policy.Sdk.Effects;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

// The policy's effects (stage 4; m7-stage4-freeze 1.2) as the contract's DeclareEffect: a
// forgotten effect is its id alone, and the SDK's record goes over as it is (the programs' bytes,
// their inputs, the places of the start outputs).
static partial class WireMapping
{
    static W.DeclareEffect ToWire(Sdk.Command.DeclareEffect declare)
    {
        var wire = new W.DeclareEffect { Id = ToWire(declare.Id) };
        if (declare.Effect is not { } effect) return wire;
        var body = effect.Body;
        wire.Body = new W.EffectBody
        {
            Kinds = { body.Kinds.Select(k => (W.EffectKind)(BitOperations.Log2((uint)k) + 1)) },
            Atoms = { body.Atoms.Select(a => (W.EffectAtom)a) },
            Cases = { body.Cases.Select(ToWire) },
            Input = (W.EffectInput)body.Input,
            Reach = body.Reach,
            Fallback = effect.Fallback is { } fallback ? ToWire(fallback) : null,
            Bindings = { body.Bindings.Select(ToWire) },
        };
        if (body.Shader is { } shader) wire.Body.Shader = ToWire(shader);
        wire.DefaultPackage = body.DefaultPackage;
        if (body.StandsFor is { } builtin) wire.StandsFor = (W.Effect)builtin;
        return wire;
    }

    static W.EffectId ToWire(EffectId id) => new() { Value = id.Value };

    static W.EffectCase ToWire(EffectCaseDecl c) => new()
    {
        Mask = c.Mask,
        Start = ToWire(c.Start),
        Values = { c.Values.Select(ToWire) },
        Frame = ToWire(c.Frame),
        Outputs = { c.Outputs.Select(o => (W.EffectOutput)o) },
    };

    static W.IrProgram ToWire(IrProgramDecl program) => new()
    {
        Code = ByteString.CopyFrom([.. program.Code]),
        Inputs = { program.Inputs.Select(ToWire) },
    };

    static W.IrSymbol ToWire(IrInput input) => input switch
    {
        IrInput.Start s => new W.IrSymbol { Start = (W.EffectSymbol)s.Symbol },
        IrInput.Frame f => new W.IrSymbol { Frame = (W.FrameSymbol)f.Symbol },
        IrInput.Driven d => new W.IrSymbol { Driven = d.Place },
        IrInput.Config c => new W.IrSymbol { Config = c.Path },
        IrInput.StartOutput o => new W.IrSymbol { StartOutput = o.Place },
        IrInput.Simulation s => new W.IrSymbol { Simulation = (W.SimulationSymbol)s.Symbol },
        IrInput.Overview o => new W.IrSymbol { Overview = (W.OverviewSymbol)o.Symbol },
        IrInput.OverviewValue v => new W.IrSymbol { OverviewValue = v.Place },
        _ => throw new ArgumentOutOfRangeException(nameof(input), input, "no input of a program of the contract"),
    };

    static W.EffectValue ToWire(EffectValueDecl value)
    {
        var wire = new W.EffectValue
        {
            Channel = ToWire(value.Prop),
            From = value.From,
            To = value.To,
            Precision = (W.EffectPrecision)value.Prop.Precision,
        };
        if (value.Velocity is { } velocity) wire.Velocity = velocity;
        switch (value.Motion)
        {
            case EffectMotionDecl.Animation a:
                wire.Animation = ToWire(a.Value);
                break;
            case EffectMotionDecl.FromConfig c:
                wire.AnimationFromConfig = c.Path;
                break;
            case EffectMotionDecl.FromTrigger t:
                wire.AnimationFromTrigger = ToWire(t.Otherwise);
                break;
            case EffectMotionDecl.Segments s:
                wire.Segments = new W.EffectSegments
                {
                    Segments =
                    {
                        s.Steps.Select(step => new W.EffectSegment
                        {
                            DelayMs = step.DelayMs,
                            DurationMs = step.DurationMs,
                            To = step.To,
                            Curve = step.Curve is { } curve ? ToWire(curve) : null,
                        }),
                    },
                };
                break;
            default:
                throw new ArgumentOutOfRangeException(nameof(value), value.Motion, "no motion of the contract");
        }
        return wire;
    }

    static W.EffectChannel ToWire(EffectProp prop) => prop.Look != 0
        ? new W.EffectChannel { Look = (W.EffectLook)prop.Look }
        : new W.EffectChannel { User = prop.Key };

    static W.EffectBinding ToWire(EffectBindingDecl binding) => new()
    {
        Channel = ToWire(binding.Prop),
        Source = (W.UiInteraction)binding.Source,
        Component = (W.UiInputComponent)binding.Component,
        Stages = { binding.Stages.Select(ToWire) },
    };
}
