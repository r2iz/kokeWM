// SPDX-License-Identifier: GPL-3.0-or-later
using System.Buffers.Binary;
using System.Globalization;
using System.Text;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// A reader of KIR1 of the tests' own (the layout of koke-ir's crate documentation), which lists a
/// program as text: what the golden files hold, so that a change of the encoder shows as the
/// instructions it changes. It refuses bytes that are not that layout.
/// </summary>
static class Kir1Listing
{
    // koke-ir's op table (the SDK's embedded copy of crates/koke-ir/data/kir1-ops.txt).
    static readonly Dictionary<byte, IrOpTable.Row> Ops = IrOpTable.Rows.ToDictionary(r => r.Code);

    static readonly string[] Types = ["f64", "i32", "bool"];

    /// <summary>The program's text: its slots, inputs, constants and instructions, one a line.</summary>
    public static string Of(IReadOnlyList<byte> code)
    {
        var bytes = code.ToArray();
        var text = new StringBuilder();
        int at = 0;
        byte[] Take(int n)
        {
            if (at + n > bytes.Length) throw new FormatException("a short program");
            var taken = bytes[at..(at + n)];
            at += n;
            return taken;
        }
        if (!Take(4).AsSpan().SequenceEqual("KIR1"u8)) throw new FormatException("no KIR1");
        int slots = BinaryPrimitives.ReadUInt16LittleEndian(Take(2));
        var types = Take(slots).Select(t => Types[t]);
        int inputs = BinaryPrimitives.ReadUInt16LittleEndian(Take(2));
        text.AppendLine($"slots {slots}: {string.Join(" ", types)}; inputs {inputs}");
        int constants = (int)BinaryPrimitives.ReadUInt32LittleEndian(Take(4));
        var table = new List<long>();
        for (int i = 0; i < constants; i++) table.Add(BinaryPrimitives.ReadInt64LittleEndian(Take(8)));
        int entries = BinaryPrimitives.ReadUInt16LittleEndian(Take(2));
        for (int e = 0; e < entries; e++)
        {
            int length = Take(1)[0];
            string name = Encoding.UTF8.GetString(Take(length));
            int count = (int)BinaryPrimitives.ReadUInt32LittleEndian(Take(4));
            text.AppendLine($"entry {name}: {count} instructions");
            int register = 0;
            for (int i = 0; i < count; i++)
            {
                var ins = Take(8);
                if (!Ops.TryGetValue(ins[0], out var row)) throw new FormatException($"instruction {i} has no op {ins[0]}");
                string op = row.Mnemonic, type = Types[ins[1]];
                var operands = new[] { BinaryPrimitives.ReadUInt16LittleEndian(ins[2..]), BinaryPrimitives.ReadUInt16LittleEndian(ins[4..]), BinaryPrimitives.ReadUInt16LittleEndian(ins[6..]) };
                if (operands.Skip(row.Operands).Any(o => o != 0)) throw new FormatException($"instruction {i} sets an operand {op} does not read");
                string line = op switch
                {
                    "const" => $"r{register} = const.{type} {Constant(table[operands[0]], type)}",
                    "input" => $"r{register} = input {operands[0]}",
                    "load" => $"r{register} = load.{type} s{operands[0]}",
                    "store" => $"store.{type} s{operands[0]} <- r{operands[1]}",
                    _ => $"r{register} = {op}.{type} {string.Join(" ", operands.Take(row.Operands).Select(o => $"r{o}"))}",
                };
                if (op != "store") register++;
                text.AppendLine("  " + line);
            }
        }
        if (at != bytes.Length) throw new FormatException($"{bytes.Length - at} bytes past the program");
        return text.ToString();
    }

    static string Constant(long bits, string type) => type switch
    {
        "f64" => BitConverter.Int64BitsToDouble(bits).ToString("R", CultureInfo.InvariantCulture),
        _ => bits.ToString(CultureInfo.InvariantCulture),
    };

    /// <summary>A declaration's text: each case's values, outputs and two programs with their inputs.</summary>
    public static string Of(EffectDeclaration declaration)
    {
        var body = declaration.Body;
        var text = new StringBuilder();
        text.AppendLine($"kinds {string.Join(" ", body.Kinds)}; atoms {string.Join(" ", body.Atoms)}; input {body.Input}; reach {body.Reach.ToString(CultureInfo.InvariantCulture)}; bindings {body.Bindings.Count}; fallback {declaration.Fallback?.Value.ToString(CultureInfo.InvariantCulture) ?? "-"}");
        foreach (var c in body.Cases)
        {
            text.AppendLine($"case {c.Mask}");
            foreach (var v in c.Values)
                text.AppendLine($"  value {Channel(v.Prop)}: from s{v.From} to s{v.To}{(v.Velocity is { } velocity ? $" velocity s{velocity}" : "")}, {Motion(v.Motion)}");
            text.AppendLine($"  outputs {string.Join(" ", c.Outputs)}");
            text.AppendLine($"  start inputs {string.Join(", ", c.Start.Inputs.Select(Input))}");
            text.Append(Indented(Of(c.Start.Code)));
            text.AppendLine($"  frame inputs {string.Join(", ", c.Frame.Inputs.Select(Input))}");
            text.Append(Indented(Of(c.Frame.Code)));
        }
        return text.ToString();
    }

    static string Indented(string lines) => string.Concat(lines.Split('\n', StringSplitOptions.RemoveEmptyEntries).Select(l => $"  {l}\n"));

    static string Channel(EffectProp prop) => (prop.Look != 0 ? prop.Look.ToString() : $"user {prop.Key}") + $" ({prop.Precision})";

    static string Motion(EffectMotionDecl motion) => motion switch
    {
        EffectMotionDecl.Animation a => $"animation {a.Value}",
        EffectMotionDecl.FromTrigger t => $"from the trigger, else {t.Otherwise}",
        EffectMotionDecl.FromConfig c => $"from config {c.Path}",
        EffectMotionDecl.Segments s => $"segments {string.Join(", ", s.Steps.Select(st => $"{st.DelayMs}+{st.DurationMs} ms to s{st.To}"))}",
        _ => "?",
    };

    static string Input(IrInput input) => input switch
    {
        IrInput.Start s => $"start {s.Symbol}",
        IrInput.Frame f => $"frame {f.Symbol}",
        IrInput.Driven d => $"driven {d.Place}",
        IrInput.Config c => $"config {c.Path}",
        IrInput.StartOutput o => $"start output {o.Place}",
        IrInput.Simulation m => $"simulation {m.Symbol}",
        _ => "?",
    };
}
