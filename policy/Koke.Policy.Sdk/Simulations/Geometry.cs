// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Simulations;

/// <summary>
/// A point or a vector of a simulation, in logical px (m7-plan 4.5). The translator knows its
/// fields, constructor and operators by its fixed table; a simulation's state may hold it.
/// </summary>
public struct Vec2(double x, double y)
{
    /// <summary>The horizontal component.</summary>
    public double X = x;

    /// <summary>The vertical component.</summary>
    public double Y = y;

    /// <summary>(0, 0).</summary>
    public static Vec2 Zero => default;

    /// <summary>The sum.</summary>
    public static Vec2 operator +(Vec2 a, Vec2 b) => new(a.X + b.X, a.Y + b.Y);

    /// <summary>The difference.</summary>
    public static Vec2 operator -(Vec2 a, Vec2 b) => new(a.X - b.X, a.Y - b.Y);

    /// <summary>The opposite.</summary>
    public static Vec2 operator -(Vec2 a) => new(-a.X, -a.Y);

    /// <summary>Scaled by <paramref name="s"/>.</summary>
    public static Vec2 operator *(double s, Vec2 a) => new(s * a.X, s * a.Y);

    /// <summary>Scaled by <paramref name="s"/>.</summary>
    public static Vec2 operator *(Vec2 a, double s) => new(a.X * s, a.Y * s);

    /// <summary>Divided by <paramref name="s"/>.</summary>
    public static Vec2 operator /(Vec2 a, double s) => new(a.X / s, a.Y / s);
}

/// <summary>A rectangle by its edges, global logical px (the rest rectangle kokeWM gives a simulation).</summary>
public struct Edges(double left, double top, double right, double bottom)
{
    /// <summary>The left edge.</summary>
    public double Left = left;

    /// <summary>The top edge.</summary>
    public double Top = top;

    /// <summary>The right edge.</summary>
    public double Right = right;

    /// <summary>The bottom edge.</summary>
    public double Bottom = bottom;

    /// <summary><see cref="Right"/> − <see cref="Left"/>.</summary>
    public readonly double Width => Right - Left;

    /// <summary><see cref="Bottom"/> − <see cref="Top"/>.</summary>
    public readonly double Height => Bottom - Top;

    /// <summary>(<see cref="Left"/>, <see cref="Top"/>).</summary>
    public readonly Vec2 TopLeft => new(Left, Top);
}

/// <summary>Functions of a simulation that .NET's <see cref="Math"/> lacks, as kokeWM computes them (KIR1's built-ins).</summary>
public static class SimulationMath
{
    /// <summary>The remainder of <paramref name="a"/> by <paramref name="b"/>, never below 0 (Rust's <c>rem_euclid</c>): <c>r = a % b; r &lt; 0 ? r + |b| : r</c>.</summary>
    public static double RemEuclid(double a, double b) => Effects.IrMath.RemEuclid(a, b);

    /// <summary>
    /// <paramref name="value"/> held between <paramref name="low"/> and <paramref name="high"/> as
    /// KIR1's clamp holds it, never throwing: below <paramref name="low"/> it is <paramref name="low"/>,
    /// else above <paramref name="high"/> it is <paramref name="high"/>, else itself (a NaN stays NaN;
    /// bounds the wrong way round give <paramref name="low"/> or <paramref name="high"/>). .NET's
    /// <c>Math.Clamp</c> throws when <paramref name="low"/> is above <paramref name="high"/>, so the
    /// translator takes it only with constant bounds in order; write this one for bounds known at run time.
    /// </summary>
    public static double Clamp(double value, double low, double high) => Effects.IrMath.Clamp(value, low, high);

    /// <summary>
    /// The length of (<paramref name="x"/>, <paramref name="y"/>), √(x² + y²), as kokeWM computes
    /// KIR1's hypot: one algorithm of IEEE 754's correctly rounded operations (fused multiply-add,
    /// sqrt, exact scaling by powers of two), the same bits in C# and in kokeWM, within 1 ulp,
    /// with IEEE 754's special cases (+∞ if either is infinite, else NaN if either is NaN) and no
    /// overflow or underflow but the result's own. Write this, not <c>double.Hypot</c>, whose
    /// value depends on the .NET it runs on (the translator refuses that one).
    /// </summary>
    /// <remarks>
    /// koke-ir's algorithm (crates/koke-ir/src/hypot.rs says why each step is there) step for
    /// step: the larger one alone when the other's exponent is 28 or more below its own; else both scaled
    /// by 2^∓600 when the larger is past 2^±400, h = √(x·x + y²), and one Newton step whose excess
    /// h² − x² − y² comes from the products' exact errors.
    /// </remarks>
    public static double Hypot(double x, double y)
    {
        double a = Math.Abs(x), b = Math.Abs(y);
        if (a == double.PositiveInfinity || b == double.PositiveInfinity) return double.PositiveInfinity;
        if (double.IsNaN(a) || double.IsNaN(b)) return QuietNaN;
        var (large, small) = a < b ? (b, a) : (a, b);
        int el = BiasedExponent(large), es = BiasedExponent(small);
        if (small == 0 || el - es > 27) return large;
        var (into, back) = el > 1023 + 400 ? (TwoPowMinus600, TwoPow600)
            : el < 1023 - 400 ? (TwoPow600, TwoPowMinus600)
            : (1.0, 1.0);
        (large, small) = (large * into, small * into);
        double ss = small * small;
        double h = Math.Sqrt(Math.FusedMultiplyAdd(large, large, ss));
        double ll = large * large, hh = h * h;
        double excess = Math.FusedMultiplyAdd(-small, small, hh - ll)
            + (Math.FusedMultiplyAdd(h, h, -hh) - Math.FusedMultiplyAdd(large, large, -ll));
        return (h - excess / (2 * h)) * back;
    }

    static readonly double TwoPow600 = BitConverter.Int64BitsToDouble((1023L + 600) << 52);
    static readonly double TwoPowMinus600 = BitConverter.Int64BitsToDouble((1023L - 600) << 52);
    static readonly double QuietNaN = BitConverter.Int64BitsToDouble(0x7ff8_0000_0000_0000);

    static int BiasedExponent(double value) => (int)((BitConverter.DoubleToInt64Bits(value) >> 52) & 0x7ff);
}
