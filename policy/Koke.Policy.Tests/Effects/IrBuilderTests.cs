// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// The SDK's one encoder of KIR1 (m7-plan 4.3): the layout koke-ir reads, folds of exact IEEE
/// results only (never <c>0 + x</c>, no transcendental function), the solver's flush of
/// subnormals, one node for one value, and only what the stores need.
/// </summary>
public class IrBuilderTests
{
    static IrLeaf? Leaves(IrBuilder builder, int node) => builder.LeafOf(node);

    /// <summary>koke-ir's own example (its crate documentation): out = time · 2, byte for byte.</summary>
    [Fact]
    public void TheEncoderWritesKokeIrsExample()
    {
        var b = new IrBuilder();
        int time = b.Read(new FrameLeaf(FrameSymbolCode.Time));
        int product = b.Apply(IrOp.Mul, time, b.Constant(2.0));
        var (code, inputs) = b.Encode("frame", [product], n => Leaves(b, n));
        var expected = new List<byte>("KIR1"u8.ToArray());
        expected.AddRange(BitConverter.GetBytes((ushort)1));
        expected.Add(0);
        expected.AddRange(BitConverter.GetBytes((ushort)1));
        expected.AddRange(BitConverter.GetBytes(1u));
        expected.AddRange(BitConverter.GetBytes(BitConverter.DoubleToInt64Bits(2.0)));
        expected.AddRange(BitConverter.GetBytes((ushort)1));
        expected.Add(5);
        expected.AddRange("frame"u8.ToArray());
        expected.AddRange(BitConverter.GetBytes(4u));
        foreach (var (op, ty, a, bb) in new (byte, byte, ushort, ushort)[] { (3, 0, 0, 0), (1, 0, 0, 0), (12, 0, 0, 1), (4, 0, 0, 2) })
        {
            expected.AddRange([op, ty]);
            expected.AddRange(BitConverter.GetBytes(a));
            expected.AddRange(BitConverter.GetBytes(bb));
            expected.AddRange(BitConverter.GetBytes((ushort)0));
        }
        Assert.True(BitConverter.IsLittleEndian);
        Assert.Equal(expected, code);
        Assert.Equal([new FrameLeaf(FrameSymbolCode.Time)], inputs);
    }

    static readonly Dictionary<string, IrOp> Ops = new()
    {
        ["add"] = IrOp.Add, ["sub"] = IrOp.Sub, ["mul"] = IrOp.Mul, ["div"] = IrOp.Div, ["neg"] = IrOp.Neg, ["lt"] = IrOp.Lt,
        ["le"] = IrOp.Le, ["eq"] = IrOp.Eq, ["ne"] = IrOp.Ne, ["and"] = IrOp.And, ["or"] = IrOp.Or, ["not"] = IrOp.Not,
        ["select"] = IrOp.Select, ["sqrt"] = IrOp.Sqrt, ["hypot"] = IrOp.Hypot, ["abs"] = IrOp.Abs, ["min"] = IrOp.Min,
        ["max"] = IrOp.Max, ["floor"] = IrOp.Floor, ["sin"] = IrOp.Sin, ["cos"] = IrOp.Cos, ["exp"] = IrOp.Exp, ["tan"] = IrOp.Tan,
        ["atan2"] = IrOp.Atan2, ["round_even"] = IrOp.RoundEven, ["round_away"] = IrOp.RoundAway, ["rem_euclid"] = IrOp.RemEuclid,
        ["clamp"] = IrOp.Clamp,
    };

    // koke-ir's typed-op semantics run on the builder's folding in Kir1SemanticsTests, from the
    // shared file (crates/koke-ir/testdata/kir1-semantics.txt).

    /// <summary>A transcendental function is computed by kokeWM's libm, never at the recording: even on a constant it is an instruction (hypot, koke-ir's own algorithm, folds: HypotTests).</summary>
    [Theory]
    [InlineData("sin")]
    [InlineData("cos")]
    [InlineData("tan")]
    [InlineData("exp")]
    [InlineData("atan2")]
    public void TranscendentalFunctionsAreNotFolded(string op)
    {
        var b = new IrBuilder();
        int one = b.Constant(1.0);
        int node = op is "atan2" ? b.Apply(Ops[op], one, one) : b.Apply(Ops[op], one);
        Assert.False(b.IsConstant(node, out _));
        var (code, _) = b.Encode("start", [node], n => Leaves(b, n));
        Assert.Contains($"= {op}.f64 r0", Kir1Listing.Of(code));
    }

    /// <summary>Only the identities that hold for every value the solver holds: x·1, 1·x, x/1, x − (+0), x + (−0), (−0) + x.</summary>
    [Fact]
    public void OnlyExactIdentitiesFold()
    {
        var b = new IrBuilder();
        int x = b.Read(new FrameLeaf(FrameSymbolCode.Time));
        Assert.Equal(x, b.Apply(IrOp.Mul, x, b.Constant(1.0)));
        Assert.Equal(x, b.Apply(IrOp.Mul, b.Constant(1.0), x));
        Assert.Equal(x, b.Apply(IrOp.Div, x, b.Constant(1.0)));
        Assert.Equal(x, b.Apply(IrOp.Sub, x, b.Constant(0.0)));
        Assert.Equal(x, b.Apply(IrOp.Add, x, b.Constant(-0.0)));
        Assert.Equal(x, b.Apply(IrOp.Add, b.Constant(-0.0), x));
        // 0 + x turns -0 into +0, x - (-0) too, and 0 · x is NaN for an infinite x: recorded.
        foreach (int kept in new[]
        {
            b.Apply(IrOp.Add, b.Constant(0.0), x), b.Apply(IrOp.Add, x, b.Constant(0.0)), b.Apply(IrOp.Sub, x, b.Constant(-0.0)),
            b.Apply(IrOp.Mul, x, b.Constant(0.0)), b.Apply(IrOp.Div, b.Constant(1.0), x), b.Apply(IrOp.Mul, x, b.Constant(-1.0)),
        })
        {
            Assert.NotEqual(x, kept);
            Assert.False(b.IsConstant(kept, out _));
        }
        int c = b.Apply(IrOp.Lt, x, b.Constant(1.0));
        Assert.Equal(c, b.Apply(IrOp.Not, b.Apply(IrOp.Not, c)));
        Assert.Equal(c, b.Apply(IrOp.And, b.Constant(true), c));
        Assert.True(b.IsConstant(b.Apply(IrOp.And, c, b.Constant(false)), out long no) && no == 0);
        Assert.True(b.IsConstant(b.Apply(IrOp.Or, b.Constant(true), c), out long yes) && yes == 1);
        Assert.Equal(x, b.Apply(IrOp.Select, c, x, x));
    }

    /// <summary>
    /// An i32 division or remainder takes a constant divisor other than 0 and -1 (koke-ir's check,
    /// J-5607: a dividend may be i32.MinValue at run time, where C# throws); x / -1 is -x.
    /// </summary>
    [Fact]
    public void AnI32DivisorIsAConstantOtherThan0AndMinus1()
    {
        var b = new IrBuilder();
        int shows = b.Apply(IrOp.Lt, b.Read(new FrameLeaf(FrameSymbolCode.Time)), b.Constant(1.0));
        int seven = b.Apply(IrOp.Select, shows, b.ConstantI32(7), b.ConstantI32(-7));
        Assert.Equal(IrType.I32, b.TypeOf(seven));
        Assert.False(b.IsConstant(seven, out _));
        int half = b.Apply(IrOp.Div, seven, b.ConstantI32(2));
        Assert.Equal(IrType.I32, b.TypeOf(half));
        Assert.Equal(IrType.I32, b.TypeOf(b.Apply(IrOp.Rem, seven, b.ConstantI32(int.MinValue))));
        foreach (var op in new[] { IrOp.Div, IrOp.Rem })
        {
            foreach (int divisor in new[] { 0, -1 })
                Assert.Contains($"divisor of {divisor}", Assert.Throws<EffectException>(() => b.Apply(op, seven, b.ConstantI32(divisor))).Message);
            Assert.Contains("constant divisor", Assert.Throws<EffectException>(() => b.Apply(op, b.ConstantI32(14), seven)).Message);
        }
        Assert.Throws<InvalidOperationException>(() => b.Apply(IrOp.Rem, b.Constant(7.0), b.Constant(2.0)));
        Assert.Throws<InvalidOperationException>(() => b.Apply(IrOp.Add, seven, b.Constant(2.0)));
        var (code, _) = b.Encode("frame", [half], n => b.LeafOf(n));
        Assert.Contains("div.i32 r", Kir1Listing.Of(code));
        Assert.Contains("i2f.f64 r", Kir1Listing.Of(code));
    }

    /// <summary>One node for one operation on the same operands, and only what the stores need is written, in the order recorded.</summary>
    [Fact]
    public void TheSameOperationIsOneNodeAndOnlyTheStoresNeedsAreWritten()
    {
        var b = new IrBuilder();
        int x = b.Read(new FrameLeaf(FrameSymbolCode.Time));
        int y = b.Read(new FrameLeaf(FrameSymbolCode.DragX));
        int sum = b.Apply(IrOp.Add, x, y);
        Assert.Equal(sum, b.Apply(IrOp.Add, x, y));
        b.Apply(IrOp.Sin, y);
        int half = b.Apply(IrOp.Mul, sum, b.Constant(0.5));
        var (code, inputs) = b.Encode("frame", [half, sum], n => Leaves(b, n));
        Assert.Equal([new FrameLeaf(FrameSymbolCode.Time), new FrameLeaf(FrameSymbolCode.DragX)], inputs);
        Assert.Equal(
            """
            slots 2: f64 f64; inputs 2
            entry frame: 7 instructions
              r0 = input 0
              r1 = input 1
              r2 = add.f64 r0 r1
              r3 = const.f64 0.5
              r4 = mul.f64 r2 r3
              store.f64 s0 <- r4
              store.f64 s1 <- r2

            """.ReplaceLineEndings("\n"),
            Kir1Listing.Of(code));
    }

    /// <summary>Slots are f64: a stored bool is 1 or 0, and a bool read as an input is the f64 other than 0.</summary>
    [Fact]
    public void BoolsCrossProgramsAsOneOrZero()
    {
        var b = new IrBuilder();
        int x = b.Read(new StartLeaf(EffectSymbolCode.Showing));
        int shows = b.Apply(IrOp.Ne, x, b.Constant(0.0));
        var (start, _) = b.Encode("start", [shows], n => Leaves(b, n));
        Assert.Contains("select.f64 r2 r3 r1", Kir1Listing.Of(start));
        var (frame, inputs) = b.Encode("frame", [b.Apply(IrOp.Select, shows, b.Constant(2.0), b.Constant(3.0))], n => n == shows ? (object)"start output 0" : null);
        Assert.Equal(["start output 0"], inputs);
        Assert.Contains("ne.bool r0 r1", Kir1Listing.Of(frame));
    }

    /// <summary>A recording that does not end (a loop of a Build on symbolic values) stops at the caps with a clear refusal.</summary>
    [Fact]
    public void ARecordingStopsAtItsCaps()
    {
        var b = new IrBuilder();
        int x = b.Read(new FrameLeaf(FrameSymbolCode.Time));
        Action growing = () =>
        {
            for (int i = 0; ; i++) x = b.Apply(IrOp.Add, x, b.Constant(i));
        };
        var distinct = Assert.Throws<EffectException>(growing);
        Assert.Contains($"{IrBuilder.MaxNodes} distinct", distinct.Message);
        var c = new IrBuilder();
        int y = c.Read(new FrameLeaf(FrameSymbolCode.Time));
        int one = c.Constant(1.0);
        Action folding = () =>
        {
            while (true) y = c.Apply(IrOp.Mul, y, one);
        };
        var endless = Assert.Throws<EffectException>(folding);
        Assert.Contains($"{IrBuilder.MaxRecorded} operations", endless.Message);
    }
}
