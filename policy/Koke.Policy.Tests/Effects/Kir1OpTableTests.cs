// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// The SDK agrees with koke-ir's op table (crates/koke-ir/data/kir1-ops.txt, which koke-ir's
/// tests hold its reader and cost to): it embeds that very file, its <see cref="IrOp"/> codes are
/// the table's (rem 15, tan 59 to clamp 64), and its weighted cost is koke-ir's.
/// </summary>
public class Kir1OpTableTests
{
    static string Shared => File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "kir1", "kir1-ops.txt"));

    [Fact]
    public void TheSdkEmbedsKokeIrsOwnTable()
    {
        Assert.Equal(Shared, IrOpTable.Text);
        Assert.True(IrOpTable.Rows.Count >= 34);
    }

    static string Snake(string pascal)
    {
        var text = new StringBuilder();
        foreach (char c in pascal)
        {
            if (char.IsUpper(c) && text.Length > 0 && !char.IsDigit(text[^1])) text.Append('_');
            text.Append(char.ToLowerInvariant(c));
        }
        return text.ToString();
    }

    [Fact]
    public void EveryOpOfTheEncoderIsTheTablesByItsCode()
    {
        var table = IrOpTable.Rows.ToDictionary(r => r.Mnemonic, r => r.Code);
        var ours = Enum.GetValues<IrOp>().ToDictionary(op => Snake(op.ToString()), op => (byte)op);
        Assert.Equal(table.OrderBy(p => p.Value), ours.OrderBy(p => p.Value));
        Assert.Equal((byte)15, table["rem"]);
        Assert.Equal([59, 60, 61, 62, 63, 64], new[] { "tan", "atan2", "round_even", "round_away", "rem_euclid", "clamp" }.Select(m => (int)table[m]));
    }

    [Fact]
    public void TheWeightsAreTheTables()
    {
        Assert.Equal(1, IrOpTable.Weight(IrOp.Add, IrType.F64));
        Assert.Equal(3, IrOpTable.Weight(IrOp.Add, IrType.I32));
        Assert.Equal(6, IrOpTable.Weight(IrOp.Rem, IrType.I32));
        Assert.Equal(34, IrOpTable.Weight(IrOp.RemEuclid, IrType.F64));
        Assert.Equal(56, IrOpTable.Weight(IrOp.Sin, IrType.F64));
        Assert.Throws<ArgumentOutOfRangeException>(() => IrOpTable.Weight(IrOp.Rem, IrType.F64));
        Assert.Throws<ArgumentOutOfRangeException>(() => IrOpTable.Weight(IrOp.Sin, IrType.I32));
    }

    /// <summary>koke-ir's example (its crate documentation): input, const, mul, store weigh 1 each.</summary>
    [Fact]
    public void AProgramCostsTheSumOfItsInstructionsWeights()
    {
        var b = new IrBuilder();
        int time = b.Read(new FrameLeaf(FrameSymbolCode.Time));
        int product = b.Apply(IrOp.Mul, time, b.Constant(2.0));
        var (code, _) = b.Encode("frame", [product], n => b.LeafOf(n));
        Assert.Equal(4, IrCost.Of(code).Units);
        int sine = b.Apply(IrOp.Sin, product);
        var (sin, _) = b.Encode("frame", [sine, product], n => b.LeafOf(n));
        var cost = IrCost.Of(sin);
        Assert.Equal(4 + 56 + 1, cost.Units);
        Assert.Equal((IrOp.Sin, IrType.F64, 1, 56L), cost.ByOp[0]);
        Assert.Throws<FormatException>(() => IrCost.Of(code.Take(code.Count - 1).ToList()));
    }
}
