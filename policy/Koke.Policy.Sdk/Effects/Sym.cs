// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// A number an effect's Build computes symbolically (m7-plan 4.2): an expression of what kokeWM
/// knows only when the effect runs (the window's rectangle, the time), which the SDK records and
/// kokeWM evaluates. A C# number converts to one (a constant); one never converts back, so a
/// branch on it does not compile: <c>if (s &gt; 0)</c>, <c>s &gt; 0 ? a : b</c> and
/// <c>Math.Sin(s)</c> are errors, and <see cref="Select(SymBool, Sym, Sym)"/>, <see cref="Sin"/>
/// and the others here take their place. It is only for the Build that made it: equality,
/// hashing and text, which would read its value, throw.
/// </summary>
public readonly struct Sym
{
    readonly IrBuilder? _builder;

    internal Sym(IrBuilder builder, int node)
    {
        _builder = builder;
        Node = node;
    }

    internal int Node { get; }

    /// <summary>The node in <paramref name="builder"/>.</summary>
    /// <exception cref="EffectException">The value is another Build's, or was never made by one (a default).</exception>
    internal int In(IrBuilder builder) => ReferenceEquals(_builder, builder)
        ? Node
        : throw new EffectException(_builder is null
            ? "a symbolic value that no Build made (a default Sym)"
            : "a symbolic value of another Build (kept from an earlier run, or another effect's)");

    static Sym Of(IrBuilder builder, IrOp op, Sym a) => new(builder, builder.Apply(op, a.In(builder)));

    static Sym Of(IrOp op, Sym a)
    {
        var builder = IrBuilder.Current;
        return Of(builder, op, a);
    }

    static Sym Of(IrOp op, Sym a, Sym b)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Apply(op, a.In(builder), b.In(builder)));
    }

    static SymBool Compare(IrOp op, Sym a, Sym b)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Apply(op, a.In(builder), b.In(builder)));
    }

    /// <summary>The constant <paramref name="value"/> (a subnormal is 0, as kokeWM reads it).</summary>
    public static implicit operator Sym(double value)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Constant(value));
    }

#pragma warning disable CS1591 // The operators are C#'s.
    public static Sym operator +(Sym a, Sym b) => Of(IrOp.Add, a, b);

    public static Sym operator -(Sym a, Sym b) => Of(IrOp.Sub, a, b);

    public static Sym operator *(Sym a, Sym b) => Of(IrOp.Mul, a, b);

    public static Sym operator /(Sym a, Sym b) => Of(IrOp.Div, a, b);

    public static Sym operator -(Sym a) => Of(IrOp.Neg, a);

    public static SymBool operator <(Sym a, Sym b) => Compare(IrOp.Lt, a, b);

    public static SymBool operator <=(Sym a, Sym b) => Compare(IrOp.Le, a, b);

    public static SymBool operator >(Sym a, Sym b) => Compare(IrOp.Lt, b, a);

    public static SymBool operator >=(Sym a, Sym b) => Compare(IrOp.Le, b, a);

    public static SymBool operator ==(Sym a, Sym b) => Compare(IrOp.Eq, a, b);

    public static SymBool operator !=(Sym a, Sym b) => Compare(IrOp.Ne, a, b);
#pragma warning restore CS1591

    /// <summary><paramref name="then"/> where <paramref name="condition"/> holds, else <paramref name="otherwise"/> (only the one taken counts; both are computed).</summary>
    public static Sym Select(SymBool condition, Sym then, Sym otherwise)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Apply(IrOp.Select, condition.In(builder), then.In(builder), otherwise.In(builder)));
    }

    /// <summary>The smaller, as <c>Math.Min</c> (NaN wins, -0 is below 0).</summary>
    public static Sym Min(Sym a, Sym b) => Of(IrOp.Min, a, b);

    /// <summary>The larger, as <c>Math.Max</c> (NaN wins, 0 is above -0).</summary>
    public static Sym Max(Sym a, Sym b) => Of(IrOp.Max, a, b);

    /// <summary><paramref name="low"/> below it, else <paramref name="high"/> above it, else <paramref name="value"/> (NaN stays NaN; <c>Math.Clamp</c>'s order without its throw).</summary>
    public static Sym Clamp(Sym value, Sym low, Sym high)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Apply(IrOp.Clamp, value.In(builder), low.In(builder), high.In(builder)));
    }

    /// <summary>The absolute value.</summary>
    public static Sym Abs(Sym value) => Of(IrOp.Abs, value);

    /// <summary>The square root (IEEE's).</summary>
    public static Sym Sqrt(Sym value) => Of(IrOp.Sqrt, value);

    /// <summary>The largest whole number not above it.</summary>
    public static Sym Floor(Sym value) => Of(IrOp.Floor, value);

    /// <summary>The nearest whole number, a half to the even one (<c>Math.Round(x)</c>'s).</summary>
    public static Sym RoundEven(Sym value) => Of(IrOp.RoundEven, value);

    /// <summary>The nearest whole number, a half away from 0 (<c>MidpointRounding.AwayFromZero</c>'s).</summary>
    public static Sym RoundAway(Sym value) => Of(IrOp.RoundAway, value);

    /// <summary>The remainder of <paramref name="a"/> by <paramref name="b"/>, never below 0 (Rust's <c>rem_euclid</c>).</summary>
    public static Sym RemEuclid(Sym a, Sym b) => Of(IrOp.RemEuclid, a, b);

    /// <summary>The sine, of radians (kokeWM's libm; not computed while recording).</summary>
    public static Sym Sin(Sym radians) => Of(IrOp.Sin, radians);

    /// <summary>The cosine, of radians.</summary>
    public static Sym Cos(Sym radians) => Of(IrOp.Cos, radians);

    /// <summary>The tangent, of radians.</summary>
    public static Sym Tan(Sym radians) => Of(IrOp.Tan, radians);

    /// <summary>e to the power of it.</summary>
    public static Sym Exp(Sym value) => Of(IrOp.Exp, value);

    /// <summary>The angle of (<paramref name="x"/>, <paramref name="y"/>) in radians.</summary>
    public static Sym Atan2(Sym y, Sym x) => Of(IrOp.Atan2, y, x);

    /// <summary>
    /// The length of (<paramref name="x"/>, <paramref name="y"/>): KIR1's hypot, koke-ir's own
    /// algorithm (<see cref="Simulations.SimulationMath.Hypot"/> computes it in C#, bit for bit), so
    /// that a constant one is folded while recording.
    /// </summary>
    public static Sym Hypot(Sym x, Sym y) => Of(IrOp.Hypot, x, y);

    /// <summary>Whether it is NaN.</summary>
    public static SymBool IsNaN(Sym value) => Compare(IrOp.Ne, value, value);

    /// <summary>Throws: a symbolic value has no value to compare while recording (use <c>==</c>, a <see cref="SymBool"/>).</summary>
    public override bool Equals(object? obj) => throw Unread("Equals");

    /// <summary>Throws: a symbolic value has no value to hash while recording.</summary>
    public override int GetHashCode() => throw Unread("GetHashCode");

    /// <summary>Throws: a symbolic value has no value to write while recording.</summary>
    public override string ToString() => throw Unread("ToString");

    internal static EffectException Unread(string what) => new(
        $"{what} would read a symbolic value, which has no value while an effect's Build runs (kokeWM evaluates it later)");
}

/// <summary>
/// A truth an effect's Build computes symbolically (<see cref="Sym"/>'s compares). It is no C#
/// bool and has no <c>true</c> or <c>false</c> operator: <c>if</c>, <c>?:</c>, <c>&amp;&amp;</c>
/// and <c>||</c> on it do not compile; <c>&amp;</c>, <c>|</c>, <c>^</c>, <c>!</c> and
/// <see cref="Sym.Select(SymBool, Sym, Sym)"/> take their place.
/// </summary>
public readonly struct SymBool
{
    readonly IrBuilder? _builder;

    internal SymBool(IrBuilder builder, int node)
    {
        _builder = builder;
        Node = node;
    }

    internal int Node { get; }

    internal int In(IrBuilder builder) => ReferenceEquals(_builder, builder)
        ? Node
        : throw new EffectException(_builder is null
            ? "a symbolic truth that no Build made (a default SymBool)"
            : "a symbolic truth of another Build (kept from an earlier run, or another effect's)");

    static SymBool Of(IrOp op, SymBool a, SymBool b)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Apply(op, a.In(builder), b.In(builder)));
    }

    /// <summary>The constant <paramref name="value"/>.</summary>
    public static implicit operator SymBool(bool value)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Constant(value));
    }

#pragma warning disable CS1591 // The operators are C#'s.
    public static SymBool operator &(SymBool a, SymBool b) => Of(IrOp.And, a, b);

    public static SymBool operator |(SymBool a, SymBool b) => Of(IrOp.Or, a, b);

    public static SymBool operator ^(SymBool a, SymBool b) => Of(IrOp.Ne, a, b);

    public static SymBool operator ==(SymBool a, SymBool b) => Of(IrOp.Eq, a, b);

    public static SymBool operator !=(SymBool a, SymBool b) => Of(IrOp.Ne, a, b);

    public static SymBool operator !(SymBool a)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Apply(IrOp.Not, a.In(builder)));
    }
#pragma warning restore CS1591

    /// <summary><paramref name="then"/> where <paramref name="condition"/> holds, else <paramref name="otherwise"/>.</summary>
    public static SymBool Select(SymBool condition, SymBool then, SymBool otherwise)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Apply(IrOp.Select, condition.In(builder), then.In(builder), otherwise.In(builder)));
    }

    /// <summary>Throws: a symbolic truth has no value to compare while recording.</summary>
    public override bool Equals(object? obj) => throw Sym.Unread("Equals");

    /// <summary>Throws: a symbolic truth has no value to hash while recording.</summary>
    public override int GetHashCode() => throw Sym.Unread("GetHashCode");

    /// <summary>Throws: a symbolic truth has no value to write while recording.</summary>
    public override string ToString() => throw Sym.Unread("ToString");
}
