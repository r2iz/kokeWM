// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// The C# reference evaluation of an effect's Build (the E0/E1 join, m7-plan 4.3): Build run on
/// values instead of symbols (<see cref="IrBuilder.Evaluating"/>: each symbol the value given,
/// every operation computed by KIR1's meaning, <see cref="IrMath"/>), for one combination of the
/// facts it reads, so that what kokeWM's solver makes of the programs the SDK recorded can be
/// held to it.
/// </summary>
static class EffectReference
{
    /// <summary>The ends (each driven value's from, then to, in order) and the frame's outputs (in the program's order).</summary>
    public static (double[] Ends, double[] Outputs) Evaluate(WindowEffect effect, IReadOnlyList<EffectAtomKind> atoms, uint mask, Func<IrLeaf, double> leaf)
    {
        var builder = IrBuilder.Evaluating(leaf);
        var context = new EffectContext(builder, atom =>
        {
            int at = atoms.ToList().IndexOf(atom);
            return at >= 0 ? (mask & (1u << at)) != 0 : throw new InvalidOperationException($"{atom} is not one of the declaration's facts");
        });
        var spec = IrBuilder.Recording(builder, () => effect.BuildIn(context));
        double Value(Sym value)
        {
            int node = value.In(builder);
            if (!builder.IsConstant(node, out long bits)) throw new InvalidOperationException("an evaluated value is not a constant");
            return builder.TypeOf(node) == IrType.F64 ? BitConverter.Int64BitsToDouble(bits) : bits;
        }
        return (
            [.. spec.Values.SelectMany(v => new[] { Value(v.From), Value(v.To) })],
            [.. EffectRecorder.Outputs(spec).Select(o => Value(o.Value))]);
    }
}
