// SPDX-License-Identifier: MIT
using System.Globalization;
using System.Reflection;

namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// KIR1's op table as koke-ir has it (m7-plan 4.3; J-5497): each op's code, the operand fields it
/// reads, and what an instruction of each type it takes weighs, read from koke-ir's own data file
/// (<c>crates/koke-ir/data/kir1-ops.txt</c>, embedded in the SDK), which koke-ir's tests hold its
/// reader and weighted cost to.
/// </summary>
static class IrOpTable
{
    /// <summary>One op: its mnemonic (the semantics table's), code, operand count and weights by type.</summary>
    public sealed record Row(string Mnemonic, byte Code, int Operands, IReadOnlyDictionary<IrType, int> Weights);

    /// <summary>The table's ops, in its order.</summary>
    public static IReadOnlyList<Row> Rows { get; } = Read();

    static readonly Dictionary<byte, Row> s_byCode = Rows.ToDictionary(r => r.Code);

    /// <summary>The data file as embedded.</summary>
    public static string Text
    {
        get
        {
            using var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("Koke.Policy.Sdk.Effects.kir1-ops.txt")
                ?? throw new InvalidOperationException("the SDK lacks its embedded KIR1 op table");
            using var reader = new StreamReader(stream);
            return reader.ReadToEnd();
        }
    }

    /// <summary>What an instruction of <paramref name="op"/> with type <paramref name="type"/> weighs, in units of about one add.</summary>
    /// <exception cref="ArgumentOutOfRangeException">koke-ir takes no such instruction.</exception>
    public static int Weight(IrOp op, IrType type) =>
        s_byCode.TryGetValue((byte)op, out var row) && row.Weights.TryGetValue(type, out int weight)
            ? weight
            : throw new ArgumentOutOfRangeException(nameof(op), $"KIR1 has no {op} of type {type}");

    /// <summary>The table's mnemonic of <paramref name="op"/>.</summary>
    public static string Mnemonic(IrOp op) => s_byCode[(byte)op].Mnemonic;

    static List<Row> Read()
    {
        var rows = new List<Row>();
        foreach (string raw in Text.Split('\n'))
        {
            string line = raw.Split('#')[0].Trim();
            if (line.Length == 0) continue;
            var words = line.Split(' ', StringSplitOptions.RemoveEmptyEntries);
            var weights = words[3..].Select(pair => pair.Split(':')).ToDictionary(
                pair => pair[0] switch
                {
                    "f64" => IrType.F64,
                    "i32" => IrType.I32,
                    "bool" => IrType.Bool,
                    var other => throw new FormatException($"the KIR1 op table names a type {other}"),
                },
                pair => int.Parse(pair[1], CultureInfo.InvariantCulture));
            rows.Add(new Row(words[0], byte.Parse(words[1], CultureInfo.InvariantCulture), int.Parse(words[2], CultureInfo.InvariantCulture), weights));
        }
        return rows;
    }
}

/// <summary>
/// The weighted cost of a KIR1 program as koke-ir counts it (its <c>cost.rs</c>): the sum of its
/// instructions' weights (<see cref="IrOpTable"/>), and the instructions it is spent on (by op and
/// type), heaviest first.
/// </summary>
sealed record IrCost(long Units, IReadOnlyList<(IrOp Op, IrType Type, int Count, long Units)> ByOp)
{
    /// <summary>The cost of <paramref name="code"/>, a program of KIR1 (all its entries).</summary>
    /// <exception cref="FormatException">It is not KIR1 as <see cref="IrBuilder"/> writes it.</exception>
    public static IrCost Of(IReadOnlyList<byte> code)
    {
        var bytes = code.ToArray();
        int at = 4;
        int U16() => BitConverter.ToUInt16(bytes, (at += 2) - 2);
        long U32() => BitConverter.ToUInt32(bytes, (at += 4) - 4);
        try
        {
            if (!bytes.AsSpan(0, 4).SequenceEqual("KIR1"u8)) throw new FormatException("not KIR1");
            int slots = U16();
            at += slots;
            U16();
            int constants = checked((int)U32() * 8);
            at += constants;
            var spent = new Dictionary<(IrOp, IrType), (int Count, long Units)>();
            for (int entries = U16(); entries > 0; entries--)
            {
                at += 1 + bytes[at];
                for (long n = U32(); n > 0; n--, at += 8)
                {
                    var (op, type) = ((IrOp)bytes[at], (IrType)bytes[at + 1]);
                    var (count, units) = spent.GetValueOrDefault((op, type));
                    spent[(op, type)] = (count + 1, units + IrOpTable.Weight(op, type));
                }
            }
            if (at != bytes.Length) throw new FormatException("bytes after the last entry");
            var byOp = spent.Select(s => (s.Key.Item1, s.Key.Item2, s.Value.Count, s.Value.Units))
                .OrderByDescending(s => s.Units).ThenBy(s => s.Item1).ThenBy(s => s.Item2).ToList();
            return new(byOp.Sum(s => s.Units), byOp);
        }
        catch (Exception e) when (e is ArgumentException or IndexOutOfRangeException or ArgumentOutOfRangeException)
        {
            throw new FormatException("not a KIR1 program", e);
        }
    }
}
