// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// The C# reference semantics of KIR1 (m7-plan 4.3's typed table, koke-ir's
/// <c>testdata/kir1-semantics.txt</c>), as koke-ir's solver has it: what <see cref="IrBuilder"/>
/// folds constants with, so that a folded value is the one kokeWM would compute, and what the
/// reference evaluation of a Build computes every operation with. A value is carried as KIR1
/// carries it, in an f64 register: an i32 as its exact double, a bool as 0 or 1.
/// </summary>
static class IrMath
{
    const long ExponentBits = 0x7ff0_0000_0000_0000;

    /// <summary>A subnormal as 0 with its sign; every other value (the zeros too) as it is.</summary>
    public static double Flush(double value)
    {
        long bits = BitConverter.DoubleToInt64Bits(value);
        return (bits & ExponentBits) == 0 ? BitConverter.Int64BitsToDouble(bits & long.MinValue) : value;
    }

    /// <summary>.NET's <c>Math.Clamp</c> order without its throw: below <paramref name="low"/> is it, else above <paramref name="high"/> is it.</summary>
    public static double Clamp(double value, double low, double high) => value < low ? low : value > high ? high : value;

    /// <summary>The truncated remainder, moved up by |<paramref name="b"/>| when it is negative (the remainder itself is not flushed first).</summary>
    public static double RemEuclid(double a, double b)
    {
        double r = a % b;
        return r < 0 ? r + Math.Abs(b) : r;
    }

    /// <summary>Whether kokeWM takes <paramref name="divisor"/> as an i32 division's or remainder's (not 0, and not -1: i32.MinValue / -1 throws in C#).</summary>
    public static bool TakesDivisor(int divisor) => divisor is not (0 or -1);

    /// <summary>The register of a constant table entry's <paramref name="bits"/> read as <paramref name="type"/> (an f64 flushed).</summary>
    /// <exception cref="ArgumentOutOfRangeException">The bits are no value of the type (an i32 out of range, a bool other than 0 and 1).</exception>
    public static double Constant(IrType type, long bits) => type switch
    {
        IrType.F64 => Flush(BitConverter.Int64BitsToDouble(bits)),
        IrType.I32 when bits is >= int.MinValue and <= int.MaxValue => bits,
        IrType.Bool when bits is 0 or 1 => bits,
        _ => throw new ArgumentOutOfRangeException(nameof(bits), $"{bits} is no {type} constant"),
    };

    /// <summary>
    /// The value of <paramref name="op"/> with result type <paramref name="type"/> on the operand
    /// registers <paramref name="a"/>, <paramref name="b"/> and <paramref name="c"/> (those it
    /// reads), each f64 flushed as it is read and the result flushed, as kokeWM computes it.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">An i32 division or remainder by 0 or -1 (kokeWM refuses those), or an op that is not a computation (const, load, input, store).</exception>
    public static double Apply(IrOp op, IrType type, double a, double b = 0, double c = 0)
    {
        (a, b, c) = (Flush(a), Flush(b), Flush(c));
        static double Truth(bool value) => value ? 1 : 0;
        double result = (op, type) switch
        {
            (IrOp.Add, IrType.I32) => unchecked((int)a + (int)b),
            (IrOp.Sub, IrType.I32) => unchecked((int)a - (int)b),
            (IrOp.Mul, IrType.I32) => unchecked((int)a * (int)b),
            (IrOp.Neg, IrType.I32) => unchecked(-(int)a),
            (IrOp.Div, IrType.I32) => (int)a / Divisor(b),
            (IrOp.Rem, IrType.I32) => (int)a % Divisor(b),
            (IrOp.Add, _) => a + b,
            (IrOp.Sub, _) => a - b,
            (IrOp.Mul, _) => a * b,
            (IrOp.Div, _) => a / b,
            (IrOp.Neg, _) => -a,
            (IrOp.Lt, _) => Truth(a < b),
            (IrOp.Le, _) => Truth(a <= b),
            (IrOp.Eq, _) => Truth(a == b),
            (IrOp.Ne, _) => Truth(a != b),
            (IrOp.And, _) => Truth(a != 0 && b != 0),
            (IrOp.Or, _) => Truth(a != 0 || b != 0),
            (IrOp.Not, _) => Truth(a == 0),
            (IrOp.Select, _) => a != 0 ? b : c,
            (IrOp.Sqrt, _) => Math.Sqrt(a),
            (IrOp.Hypot, _) => Simulations.SimulationMath.Hypot(a, b),
            (IrOp.Abs, _) => Math.Abs(a),
            (IrOp.Min, _) => Math.Min(a, b),
            (IrOp.Max, _) => Math.Max(a, b),
            (IrOp.Floor, _) => Math.Floor(a),
            (IrOp.Sin, _) => Math.Sin(a),
            (IrOp.Cos, _) => Math.Cos(a),
            (IrOp.Exp, _) => Math.Exp(a),
            (IrOp.Tan, _) => Math.Tan(a),
            (IrOp.Atan2, _) => Math.Atan2(a, b),
            (IrOp.RoundEven, _) => Math.Round(a, MidpointRounding.ToEven),
            (IrOp.RoundAway, _) => Math.Round(a, MidpointRounding.AwayFromZero),
            (IrOp.RemEuclid, _) => RemEuclid(a, b),
            (IrOp.Clamp, _) => Clamp(a, b, c),
            (IrOp.I2F, _) => a,
            _ => throw new ArgumentOutOfRangeException(nameof(op), $"{op} computes nothing on registers"),
        };
        return Flush(result);
    }

    static int Divisor(double register)
    {
        int divisor = (int)register;
        return TakesDivisor(divisor)
            ? divisor
            : throw new ArgumentOutOfRangeException(nameof(register), $"kokeWM refuses an i32 divisor of {divisor}");
    }
}
