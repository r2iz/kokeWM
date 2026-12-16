// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// KIR1's hypot is one algorithm, koke-ir's (m7-plan 4.3): the SDK's <see cref="SimulationMath.Hypot"/>
/// runs its steps, and gives koke-ir's bits on the shared stream (crates/koke-ir/testdata/hypot-bits.txt),
/// as the algorithm on the pairs as they are and as KIR1's hypot (the reference <c>IrMath.Apply</c>,
/// operands and result flushed); <c>IrBuilder</c> folds a constant hypot to the same value.
/// </summary>
public class HypotTests
{
    sealed record Shared(ulong Seed, long Pairs, ulong Raw, ulong Kir1)
    {
        public static Shared Read()
        {
            var lines = File.ReadAllLines(Path.Combine(AppContext.BaseDirectory, "kir1", "hypot-bits.txt"));
            ulong Field(string name)
            {
                var value = lines.Single(l => l.StartsWith(name + " ", StringComparison.Ordinal))[(name.Length + 1)..].Trim();
                return value.StartsWith("0x", StringComparison.Ordinal)
                    ? ulong.Parse(value[2..], NumberStyles.HexNumber, CultureInfo.InvariantCulture)
                    : ulong.Parse(value, CultureInfo.InvariantCulture);
            }
            return new(Field("seed"), (long)Field("pairs"), Field("raw"), Field("kir1"));
        }
    }

    /// <summary>SplitMix64 and the stream's pairs, as koke-ir's test makes them.</summary>
    sealed class SplitMix(ulong state)
    {
        ulong _state = state;

        public ulong Next()
        {
            _state += 0x9e37_79b9_7f4a_7c15;
            ulong z = _state;
            z = (z ^ (z >> 30)) * 0xbf58_476d_1ce4_e5b9;
            z = (z ^ (z >> 27)) * 0x94d0_49bb_1331_11eb;
            return z ^ (z >> 31);
        }

        public (double A, double B) Pair()
        {
            ulong u = Next(), v = Next();
            ulong b = v;
            if ((v & 1) == 1)
            {
                ulong exponent = (u >> 52) & 0x7ff, less = (v >> 1) & 31;
                exponent = exponent > less ? exponent - less : 0;
                b = (v & 0x800f_ffff_ffff_ffff) | (exponent << 52);
            }
            return (BitConverter.UInt64BitsToDouble(u), BitConverter.UInt64BitsToDouble(b));
        }
    }

    sealed class Fnv
    {
        public ulong Value { get; private set; } = 0xcbf2_9ce4_8422_2325;

        public void Eat(double v)
        {
            ulong bits = BitConverter.DoubleToUInt64Bits(v);
            for (int i = 0; i < 8; i++) Value = (Value ^ ((bits >> (8 * i)) & 0xff)) * 0x0100_0000_01b3;
        }
    }

    /// <summary>The generator is SplitMix64 itself (its reference outputs from seed 1234567), as hypot-bits.txt says.</summary>
    [Fact]
    public void TheGeneratorIsSplitMix64()
    {
        var rng = new SplitMix(1_234_567);
        Assert.Equal([6457827717110365317UL, 3203168211198807973UL, 9817491932198370423UL], new[] { rng.Next(), rng.Next(), rng.Next() });
    }

    /// <summary>The shared stream's digests: the SDK method's, and the reference semantics' (flushed).</summary>
    [Fact]
    public void TheSharedStreamGivesKokeIrsBits()
    {
        var shared = Shared.Read();
        Assert.True(shared.Pairs >= 1_000_000);
        var rng = new SplitMix(shared.Seed);
        Fnv raw = new(), kir1 = new();
        for (long n = 0; n < shared.Pairs; n++)
        {
            var (a, b) = rng.Pair();
            raw.Eat(SimulationMath.Hypot(a, b));
            kir1.Eat(IrMath.Apply(IrOp.Hypot, IrType.F64, a, b));
        }
        Assert.Equal($"raw {shared.Raw:x16} kir1 {shared.Kir1:x16}", $"raw {raw.Value:x16} kir1 {kir1.Value:x16}");
    }

    /// <summary>IEEE 754's special cases: +∞ over NaN, NaN (the positive quiet one) over the rest, |x| beside 0.</summary>
    [Fact]
    public void TheSpecialCasesAreIeees()
    {
        double inf = double.PositiveInfinity;
        foreach (double v in new[] { 0.0, -0.0, 1.0, -3.5, double.MaxValue, double.Epsilon, inf, -inf, double.NaN })
        {
            Assert.Equal(inf, SimulationMath.Hypot(inf, v));
            Assert.Equal(inf, SimulationMath.Hypot(v, -inf));
            if (double.IsInfinity(v)) continue;
            Assert.Equal(0x7ff8_0000_0000_0000UL, BitConverter.DoubleToUInt64Bits(SimulationMath.Hypot(double.NaN, v)));
            if (double.IsNaN(v)) continue;
            Assert.Equal(BitConverter.DoubleToUInt64Bits(Math.Abs(v)), BitConverter.DoubleToUInt64Bits(SimulationMath.Hypot(-0.0, v)));
        }
        Assert.Equal(inf, SimulationMath.Hypot(double.MaxValue, double.MaxValue));
        Assert.Equal(double.MaxValue, SimulationMath.Hypot(double.MaxValue, 1));
        Assert.Equal(5.0, SimulationMath.Hypot(3, -4));
    }

    /// <summary>The builder folds a constant hypot (it no longer leaves it to kokeWM's libm) to the reference's value.</summary>
    [Theory]
    [InlineData(3.0, 4.0)]
    [InlineData(4.8438803442838874e61, 5.258675515801647e53)]
    [InlineData(7.498401319157009e-8, -1.5259043581297197e-8)]
    [InlineData(1e-310, 1.0)]
    public void TheBuilderFoldsHypot(double a, double b)
    {
        var builder = new IrBuilder();
        int node = builder.Apply(IrOp.Hypot, builder.Constant(a), builder.Constant(b));
        Assert.True(builder.IsConstant(node, out long bits));
        Assert.Equal(BitConverter.DoubleToInt64Bits(IrMath.Apply(IrOp.Hypot, IrType.F64, a, b)), bits);
    }
}
