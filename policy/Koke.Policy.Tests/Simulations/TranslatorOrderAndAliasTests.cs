// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// The translated programs keep three rules of C#'s that the symbolic run could lose (m7-plan 4.3:
/// the translated program computes what the C# computes): arguments run in the order they are
/// written, named ones too; a non-readonly struct method called on a readonly place (an
/// <c>in</c> parameter, a readonly field, <c>this</c> in a readonly member) runs on a copy; and an
/// <c>out</c> variable declared inside a <c>?:</c> lives in the enclosing block, so a later
/// run-time branch that writes it joins by select. Each simulation runs as C# and as its program
/// on a few inputs, and every slot is the same, bit for bit.
/// </summary>
public class TranslatorOrderAndAliasTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    const string Named = """
        using System;
        using Koke.Policy.Sdk.Simulations;

        public struct NamedState { public double A; public double D; public double E; }

        public sealed class Named : WindowSimulation<NamedState>
        {
            static double Pair(double first, double second)
            {
                return first * 10 + second;
            }

            protected override void Step(ref NamedState s, in SimulationInput i)
            {
                double k = i.Dt;
                s.A = Pair(second: k++, first: k);
                double m = i.Scale;
                s.D = Math.Atan2(x: m++, y: m);
                double n = i.Scale;
                s.E = new Vec2(y: n++, x: n).X;
            }
        }
        """;

    const string Copies = """
        using Koke.Policy.Sdk.Simulations;

        public struct Counter
        {
            public double N;

            public double Bump()
            {
                N += 1;
                return N;
            }
        }

        public struct Holder
        {
            public readonly Counter R;

            public double Use()
            {
                return R.Bump() + R.N;
            }
        }

        public struct CopyState { public Counter K; public Holder H; public double B; public double U; }

        public sealed class Copies : WindowSimulation<CopyState>
        {
            static double Peek(in Counter c)
            {
                double r = c.Bump();
                return r + c.N;
            }

            protected override void Step(ref CopyState s, in SimulationInput i)
            {
                s.K.N += i.Dt;
                s.B = Peek(in s.K);
                s.U = s.H.Use();
            }
        }
        """;

    const string OutVar = """
        using Koke.Policy.Sdk.Simulations;

        public struct OutState { public double C; }

        public sealed class OutVar : WindowSimulation<OutState>
        {
            static double Give(double v, out double x)
            {
                x = v;
                return v;
            }

            protected override void Step(ref OutState s, in SimulationInput i)
            {
                double y = i.Scale > 1 ? Give(i.Dt, out double x) : 0.0;
                x = 1.0;
                if (i.Scale > 1.5) x = 7.0;
                s.C = x + y;
            }
        }
        """;

    [Theory]
    [InlineData(nameof(Named))]
    [InlineData(nameof(Copies))]
    [InlineData(nameof(OutVar))]
    public async Task TheProgramKeepsCSharpsOrderCopiesAndScopes(string name)
    {
        var source = name switch { nameof(Named) => Named, nameof(Copies) => Copies, _ => OutVar };
        var translated = await Translated.CompileAsync(shared, source);
        var sim = translated.Of(name);
        var slots = sim.NewSlots();
        int n = 0;
        foreach (var scale in new[] { 1.0, 2.0, 1.25, 0.5, 3.0 })
        {
            var input = new SimulationInput { Dt = 1.0 / 240, Scale = scale };
            sim.RunNative("step", input);
            sim.RunProgram("step", slots, input);
            var native = sim.NativeSlots();
            for (int i = 0; i < slots.Length; i++)
            {
                if (BitConverter.DoubleToInt64Bits(native[i]) != BitConverter.DoubleToInt64Bits(slots[i]))
                    Assert.Fail($"{name} step #{n} (scale {scale}): {sim.Programs.SlotNames[i]} is {native[i]:R} in C#, {slots[i]:R} translated");
            }
            n++;
        }
    }

    const string Specials = """
        using System;
        using Koke.Policy.Sdk.Simulations;

        public struct SpecialState
        {
            public double R0, R1, R2, F, Sq, Ab, Mn, Mx, Cl, Mc, Re, Sel, Ad, Sb, Ml, Dv, Ng, Sn, Cs, Tn, Ex, At, Hy;
            public bool Nan, Lt, Le, Eq;
            public int I, J, K, L;
        }

        public sealed class Specials : WindowSimulation<SpecialState>
        {
            protected override void Init(ref SpecialState s, in SimulationInput i)
            {
                s.I = int.MaxValue;
                s.J = int.MinValue;
            }

            protected override void Step(ref SpecialState s, in SimulationInput i)
            {
                double a = i.Dt, b = i.Scale, c = i.Pointer.X;
                s.R0 = Math.Round(a);
                s.R1 = Math.Round(a, MidpointRounding.AwayFromZero);
                s.R2 = Math.Round(a, MidpointRounding.ToEven);
                s.F = Math.Floor(a);
                s.Sq = Math.Sqrt(a);
                s.Ab = Math.Abs(a);
                s.Mn = Math.Min(a, b);
                s.Mx = Math.Max(a, b);
                s.Cl = SimulationMath.Clamp(a, b, b + Math.Abs(c));
                s.Mc = Math.Clamp(a, -2.5, 2.5);
                s.Re = SimulationMath.RemEuclid(a, b);
                s.Sel = a < b ? c : -c;
                s.Ad = a + b;
                s.Sb = a - b;
                s.Ml = a * b;
                s.Dv = a / b;
                s.Ng = -a;
                s.Sn = Math.Sin(a);
                s.Cs = Math.Cos(a);
                s.Tn = Math.Tan(a);
                s.Ex = Math.Exp(a);
                s.At = Math.Atan2(a, b);
                s.Hy = SimulationMath.Hypot(a, b);
                s.Nan = double.IsNaN(s.Dv);
                s.Lt = a < b;
                s.Le = a <= b;
                s.Eq = a == b;
                s.I = s.I * 3 + 7;
                s.J = s.J - s.I;
                s.K = -s.J / 7 % 5 + Math.Min(s.I, s.J) - Math.Max(s.K, -s.I);
                s.L = s.I % -3 + s.J / -2;
            }
        }
        """;

    static readonly double[] Special =
    [
        0.0, -0.0, 1, -1, 0.5, -0.5, 1.5, -1.5, 2.5, -2.5, 0.49999999999999994, -0.49999999999999994,
        4503599627370497, -4503599627370497, 3, -3, 7.25, -7.25, 1e300, -1e300,
        double.PositiveInfinity, double.NegativeInfinity, double.NaN, 0.001, -1000,
    ];

    /// <summary>
    /// The built-ins, arithmetic, compares and select of the translated program on ±0, ±inf, NaN,
    /// midpoint ties and signs of RemEuclid (no subnormal, which KIR1 flushes and C# keeps), and i32
    /// arithmetic that wraps, against the same C#: equal bits (any NaN matches NaN).
    /// </summary>
    [Fact]
    public async Task TheBuiltInsOnSpecialValuesComputeWhatTheCSharpComputes()
    {
        var translated = await Translated.CompileAsync(shared, Specials);
        var sim = translated.Of(nameof(Specials));
        var slots = sim.NewSlots();
        sim.RunNative("init", default);
        sim.RunProgram("init", slots, default);
        int n = 0;
        foreach (var a in Special)
        {
            foreach (var b in Special)
            {
                var input = new SimulationInput { Dt = a, Scale = b, Pointer = new Vec2(Special[(n * 7) % Special.Length], 0) };
                sim.RunNative("step", input);
                sim.RunProgram("step", slots, input);
                var native = sim.NativeSlots();
                for (int i = 0; i < slots.Length; i++)
                {
                    bool same = BitConverter.DoubleToInt64Bits(native[i]) == BitConverter.DoubleToInt64Bits(slots[i])
                        || (double.IsNaN(native[i]) && double.IsNaN(slots[i]));
                    if (!same)
                        Assert.Fail($"step #{n} ({a:R}, {b:R}): {sim.Programs.SlotNames[i]} is {native[i]:R} in C#, {slots[i]:R} translated");
                }
                n++;
            }
        }
    }
}
