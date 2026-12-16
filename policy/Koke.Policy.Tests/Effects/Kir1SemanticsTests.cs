// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// E0's done criterion on the C# side (m7-plan 4.3, CX1-6): every case of koke-ir's typed-op
/// semantics (crates/koke-ir/testdata/kir1-semantics.txt, the file koke-ir's own table test runs)
/// holds for the C# reference semantics (<see cref="IrMath"/>) and for <see cref="IrBuilder"/>:
/// on constants it folds the case to the solver's value, except a transcendental function of
/// kokeWM's libm, which it records and which the reference evaluation
/// (<see cref="IrBuilder.Evaluating"/>) computes (hypot is koke-ir's own algorithm, which it
/// folds); a case kokeWM refuses the builder refuses when it records.
/// </summary>
public class Kir1SemanticsTests
{
    static readonly string[] Transcendental = ["sin", "cos", "tan", "exp", "atan2"];

    static IEnumerable<string> Lines() =>
        File.ReadLines(Path.Combine(AppContext.BaseDirectory, "kir1", "kir1-semantics.txt"))
            .Select(line => line.Split('#')[0].Trim())
            .Where(line => line.Length > 0);

    public static TheoryData<string> Cases() => [.. Lines()];

    sealed record Case(string Op, IrType Type, IReadOnlyList<(string Type, string Value)> Operands, (string Type, string Value)? Result)
    {
        public static Case Of(string line)
        {
            int eq = line.IndexOf(" = ", StringComparison.Ordinal);
            var words = line[..eq].Split(' ');
            string result = line[(eq + 3)..];
            var (op, type) = Typed(words[0], '.');
            return new(op, TypeOf(type), [.. words[1..].Select(w => Typed(w, ':'))], result == "refused" ? null : Typed(result, ':'));
        }

        static (string, string) Typed(string text, char at) => (text[..text.IndexOf(at)], text[(text.IndexOf(at) + 1)..]);

        public IrOp Code => (IrOp)IrOpTable.Rows.Single(r => r.Mnemonic == Op).Code;
    }

    static IrType TypeOf(string name) => name switch
    {
        "f64" => IrType.F64,
        "i32" => IrType.I32,
        "bool" => IrType.Bool,
        _ => throw new FormatException(name),
    };

    static double F64(string text) => text switch
    {
        "nan" => double.NaN,
        "inf" => double.PositiveInfinity,
        "-inf" => double.NegativeInfinity,
        _ => double.Parse(text, CultureInfo.InvariantCulture),
    };

    static long Bits(string text) => text.StartsWith("0x", StringComparison.Ordinal)
        ? (long)ulong.Parse(text[2..], NumberStyles.HexNumber, CultureInfo.InvariantCulture)
        : long.Parse(text, CultureInfo.InvariantCulture);

    static double Register((string Type, string Value) value) => value.Type switch
    {
        "f64" => F64(value.Value),
        "i32" => int.Parse(value.Value, CultureInfo.InvariantCulture),
        "bool" => value.Value == "1" ? 1 : 0,
        _ => throw new FormatException(value.Type),
    };

    // An f64 compares by its bits (-0 is not 0), and any NaN is a NaN.
    static void Same((string Type, string Value) expected, double got, string line)
    {
        double want = Register(expected);
        if (double.IsNaN(want)) Assert.True(double.IsNaN(got), $"{line}: got {got}");
        else Assert.True(BitConverter.DoubleToInt64Bits(want) == BitConverter.DoubleToInt64Bits(got), $"{line}: got {got.ToString("R", CultureInfo.InvariantCulture)}");
    }

    [Fact]
    public void TheSharedTableIsReadWhole()
    {
        var cases = Lines().Select(Case.Of).ToList();
        Assert.True(cases.Count >= 217, $"{cases.Count} cases");
        Assert.Subset(IrOpTable.Rows.Select(r => r.Mnemonic).Except(["load", "input", "store"]).ToHashSet(), cases.Select(c => c.Op).ToHashSet());
    }

    /// <summary>The C# reference semantics give the case's value, or refuse what kokeWM refuses.</summary>
    [Theory]
    [MemberData(nameof(Cases))]
    public void TheReferenceGivesTheCasesValue(string line)
    {
        var c = Case.Of(line);
        Func<double> run;
        if (c.Op == "const")
        {
            run = () => IrMath.Constant(c.Type, Bits(c.Operands[0].Value));
        }
        else
        {
            var r = c.Operands.Select(Register).Concat([0.0, 0.0]).Take(3).ToArray();
            run = () => IrMath.Apply(c.Code, c.Type, r[0], r[1], r[2]);
        }
        if (c.Result is not { } result)
        {
            Assert.Throws<ArgumentOutOfRangeException>(() => run());
            return;
        }
        Same(result, run(), line);
    }

    // The constant node of `operand` as the SDK records it.
    static int Constant(IrBuilder b, (string Type, string Value) operand) => operand.Type switch
    {
        "f64" => b.Constant(F64(operand.Value)),
        "i32" => b.ConstantI32(int.Parse(operand.Value, CultureInfo.InvariantCulture)),
        "bool" => b.Constant(operand.Value == "1"),
        _ => throw new FormatException(operand.Type),
    };

    static double RegisterOf(IrBuilder b, int node)
    {
        Assert.True(b.IsConstant(node, out long bits), "not folded");
        return b.TypeOf(node) switch
        {
            IrType.F64 => BitConverter.Int64BitsToDouble(bits),
            _ => bits,
        };
    }

    static int Record(IrBuilder b, Case c)
    {
        var operands = c.Operands.Select(o => Constant(b, o)).ToArray();
        return operands.Length switch
        {
            1 => b.Apply(c.Code, operands[0]),
            2 => b.Apply(c.Code, operands[0], operands[1]),
            _ => b.Apply(c.Code, operands[0], operands[1], operands[2]),
        };
    }

    /// <summary>
    /// The builder on constants: it folds the case to the case's value (of the case's type), or
    /// refuses it when it records (an i32 divisor of 0 or -1); a transcendental function it records
    /// as an instruction, and the reference evaluation folds it to the case's value.
    /// </summary>
    [Theory]
    [MemberData(nameof(Cases))]
    public void TheBuilderFoldsTheCaseOrRefusesIt(string line)
    {
        var c = Case.Of(line);
        var b = new IrBuilder();
        if (c.Op == "const")
        {
            long bits = Bits(c.Operands[0].Value);
            // The builder makes constants of values, never of bits that are no value of the type.
            if (c.Result is not { } constant)
            {
                Assert.Throws<ArgumentOutOfRangeException>(() => IrMath.Constant(c.Type, bits));
                return;
            }
            int node = c.Type switch
            {
                IrType.F64 => b.Constant(BitConverter.Int64BitsToDouble(bits)),
                IrType.I32 => b.ConstantI32(checked((int)bits)),
                _ => b.Constant(bits == 1),
            };
            Same(constant, RegisterOf(b, node), line);
            return;
        }
        if (c.Result is not { } result)
        {
            var refused = Assert.Throws<EffectException>(() => Record(b, c));
            Assert.Contains("divisor", refused.Message);
            return;
        }
        int folded = Record(b, c);
        Assert.Equal(c.Type, b.TypeOf(folded));
        if (Transcendental.Contains(c.Op))
        {
            Assert.False(b.IsConstant(folded, out _), $"{line}: folded when it records");
            var evaluating = IrBuilder.Evaluating(leaf => throw new InvalidOperationException($"no leaf: {leaf}"));
            folded = Record(evaluating, c);
            Same(result, RegisterOf(evaluating, folded), line);
            return;
        }
        Same(result, RegisterOf(b, folded), line);
    }
}
