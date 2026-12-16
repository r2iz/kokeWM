// SPDX-License-Identifier: MIT
using System.Buffers.Binary;
using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Text;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Sdk.Overview;

/// <summary>The values an overview program reads (the contract's OverviewSymbol, freeze table 1.4).</summary>
enum OverviewSymbolCode
{
    Open = 1,
    Index = 2,
    Count = 3,
    Choice = 4,
    ChoiceMotion = 5,
    DragX = 6,
    DragY = 7,
    Wheel = 8,
    OutputWidth = 9,
    OutputHeight = 10,
    ItemLeft = 11,
    ItemTop = 12,
    ItemRight = 13,
    ItemBottom = 14,
    Rows = 15,
    Columns = 16,
}

/// <summary>What an overview program reads that is not a symbol: a config value, or a driven value of the mode or the item (by its place among them).</summary>
abstract record OverviewExtra
{
    public sealed record Config(string Path) : OverviewExtra;

    public sealed record ModeValue(int Place) : OverviewExtra;

    public sealed record ItemValue(int Place) : OverviewExtra;
}

/// <summary>A value an overview program reads from outside, as the SDK's encoder holds it.</summary>
sealed record OverviewLeaf(OverviewSymbolCode? Symbol, OverviewExtra? Extra) : IrLeaf(IrPhase.Frame);

/// <summary>
/// A frame program translated: its outputs (every one an f64 slot, by its lane's name), the KIR1
/// program of its one entry, <c>frame</c>, that stores every output and loads none, and its inputs
/// with the driven values by kind and place (the mode's count is known only with the mode).
/// </summary>
sealed record OverviewProgram(IReadOnlyList<string> Outputs, UiList<byte> Code, IReadOnlyList<OverviewLeaf> Inputs);

/// <summary>An overview mode that cannot be declared: its compile ran no translator, or it is past a cap of the contract.</summary>
public sealed class OverviewException(string message, Exception? inner = null) : Exception(message, inner);

/// <summary>
/// The translated frame programs of a policy's compile (m7-plan 4.3, 4.6): the translator's
/// generated code registers each program's raw instructions as it loads (<see cref="Register"/>);
/// the SDK replays them through its one encoder the first time they are asked for.
/// </summary>
public static class OverviewPrograms
{
    /// <summary>The most outputs of a frame program (KIR1's slots, as a simulation's state).</summary>
    public const int MaxOutputs = 1024;

    /// <summary>The highest weighted cost of a frame program, and of a driven value's target (DeclarationLimits.overview_cost).</summary>
    public const int MaxCost = 8192;

    static readonly ConditionalWeakTable<Type, string> s_payloads = new();
    static readonly ConditionalWeakTable<Type, Lazy<OverviewProgram>> s_programs = new();

    /// <summary>Called by the translator's generated code only, as its module loads.</summary>
    [EditorBrowsable(EditorBrowsableState.Never)]
    public static void Register(Type frame, string payload)
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentNullException.ThrowIfNull(payload);
        s_payloads.AddOrUpdate(frame, payload);
    }

    /// <summary>The program of <paramref name="frame"/>, replayed once.</summary>
    /// <exception cref="OverviewException">Its compile ran no translator, or the program is past kokeWM's caps.</exception>
    internal static OverviewProgram Of(Type frame)
    {
        RuntimeHelpers.RunModuleConstructor(frame.Module.ModuleHandle);
        if (!s_payloads.TryGetValue(frame, out var payload))
            throw new OverviewException($"{frame.Name} has no translated program: its compile ran no translator (kokeWM's compiles run Koke.Policy.Translate)");
        string name = frame.Name;
        return s_programs.GetValue(frame, _ => new Lazy<OverviewProgram>(() => Replay(payload, name))).Value;
    }

    /// <summary>
    /// Replays a payload: base64 of <c>"KOP1"</c>; u16 output count and per output a u8-length UTF-8
    /// name; u16 extra input count and per input its kind (0 a config path, 1 a mode value, 2 an
    /// item value) and a u16-length UTF-8 path or a u16 place; one entry, <c>frame</c>, as a
    /// simulation's payload has it (<see cref="Simulations.SimulationPrograms"/>). An input's raw
    /// operand names an OverviewSymbol (0 is OverviewSymbol 1) or, from 16, an extra input.
    /// </summary>
    /// <exception cref="OverviewException">The payload is not one, or the program is past kokeWM's caps.</exception>
    internal static OverviewProgram Replay(string payload, string where = "an overview frame")
    {
        byte[] bytes;
        try
        {
            bytes = Convert.FromBase64String(payload);
        }
        catch (FormatException e)
        {
            throw new OverviewException($"{where}'s translated program is no payload of this SDK's translator", e);
        }
        try
        {
            return new Reader(bytes, where).Read();
        }
        catch (Exception e) when (e is ArgumentException or IndexOutOfRangeException or InvalidOperationException or OverflowException or FormatException)
        {
            throw new OverviewException($"{where}'s translated program is no payload of this SDK's translator: {e.Message}", e);
        }
    }

    /// <summary>The weighted cost of <paramref name="code"/> past <see cref="MaxCost"/>, as the SDK says it; null within it.</summary>
    internal static string? PastCost(string where, string program, UiList<byte> code)
    {
        var cost = IrCost.Of(code);
        if (cost.Units <= MaxCost) return null;
        var (op, type, count, _) = cost.ByOp[0];
        return $"{where}'s {program} program costs {cost.Units} units, more than kokeWM's {MaxCost} for an overview's program " +
            $"(each op weighs its worst time in adds: here {count} {IrOpTable.Mnemonic(op)} at {IrOpTable.Weight(op, type)} units each)";
    }

    sealed class Reader(byte[] bytes, string where)
    {
        const int Symbols = 16;
        int _at;

        int U8() => bytes[_at++];

        int U16() => BinaryPrimitives.ReadUInt16LittleEndian(bytes.AsSpan((_at += 2) - 2));

        int I32() => BinaryPrimitives.ReadInt32LittleEndian(bytes.AsSpan((_at += 4) - 4));

        int Count() => checked((int)BinaryPrimitives.ReadUInt32LittleEndian(bytes.AsSpan((_at += 4) - 4)));

        string Text(int length) => Encoding.UTF8.GetString(bytes.AsSpan((_at += length) - length, length));

        public OverviewProgram Read()
        {
            if (!bytes.AsSpan(0, 4).SequenceEqual("KOP1"u8)) throw new FormatException("no KOP1");
            _at = 4;
            int outputCount = U16();
            if (outputCount > MaxOutputs)
                throw new OverviewException($"{where} writes {outputCount} outputs, more than kokeWM's {MaxOutputs}");
            var outputs = new List<string>();
            for (int i = 0; i < outputCount; i++) outputs.Add(Text(U8()));
            if (outputs.GroupBy(o => o, StringComparer.Ordinal).FirstOrDefault(g => g.Count() > 1) is { } twice)
                throw new OverviewException($"{where}'s translated program names the output {twice.Key} twice");
            var extras = new List<OverviewExtra>();
            for (int i = U16(); i > 0; i--)
            {
                extras.Add(U8() switch
                {
                    0 => new OverviewExtra.Config(Text(U16())),
                    1 => new OverviewExtra.ModeValue(U16()),
                    2 => new OverviewExtra.ItemValue(U16()),
                    var kind => throw new FormatException($"extra input kind {kind}"),
                });
            }
            if (U8() != 1) throw new FormatException("not one entry");
            if (Text(U8()) != "frame") throw new FormatException("no frame entry");
            var program = Entry(outputs, extras);
            if (_at != bytes.Length) throw new FormatException("bytes after the entry");
            return program;
        }

        OverviewProgram Entry(List<string> outputs, List<OverviewExtra> extras)
        {
            int outputCount = outputs.Count;
            var constants = new long[Count()];
            for (int i = 0; i < constants.Length; i++)
            {
                constants[i] = BinaryPrimitives.ReadInt64LittleEndian(bytes.AsSpan(_at, 8));
                _at += 8;
            }
            var builder = new IrBuilder();
            int count = Count();
            var nodes = new int[count];
            var stores = new SortedDictionary<int, int>();
            for (int n = 0; n < count; n++)
            {
                var op = (IrOp)U8();
                var type = (IrType)U8();
                int a = I32(), b = I32(), c = I32();
                int Earlier(int raw) => raw >= 0 && raw < n ? nodes[raw] : throw new FormatException($"raw {n} names {raw}");
                switch (op)
                {
                    case IrOp.Const:
                        nodes[n] = type switch
                        {
                            IrType.F64 => builder.Constant(BitConverter.Int64BitsToDouble(constants[a])),
                            IrType.I32 => builder.ConstantI32(checked((int)constants[a])),
                            _ => builder.Constant(constants[a] != 0),
                        };
                        break;
                    case IrOp.Input:
                        nodes[n] = builder.Read(a < Symbols ? new OverviewLeaf((OverviewSymbolCode)(a + 1), null) : new OverviewLeaf(null, extras[a - Symbols]));
                        break;
                    case IrOp.Store:
                        if (type != IrType.F64 || a < 0 || a >= outputCount) throw new FormatException($"a store of {type} to output {a}");
                        stores[a] = Earlier(b);
                        nodes[n] = -1;
                        break;
                    case IrOp.Load:
                        throw new FormatException("a frame program loads no output");
                    default:
                        int operands = IrOpTable.Rows.Single(r => r.Code == (byte)op).Operands;
                        nodes[n] = builder.Apply(op, Earlier(a), operands > 1 ? Earlier(b) : -1, operands > 2 ? Earlier(c) : -1);
                        break;
                }
            }
            if (stores.Count != outputCount) throw new FormatException($"{stores.Count} of {outputCount} outputs stored");
            List<int> stored = [.. stores.Values];
            List<OverviewLeaf> inputs = [];
            var (code, reads) = builder.Encode("frame", stored, node => builder.LeafOf(node) is OverviewLeaf leaf ? leaf : null);
            inputs.AddRange(reads);
            if (code.Count > EffectRecorder.MaxProgramBytes)
                throw new OverviewException($"{where}'s frame program is {code.Count} bytes, more than {EffectRecorder.MaxProgramBytes}");
            if (inputs.Count > EffectRecorder.MaxProgramInputs)
                throw new OverviewException($"{where}'s frame program reads {inputs.Count} inputs, more than {EffectRecorder.MaxProgramInputs}");
            if (PastCost(where, "frame", code) is { } past) throw new OverviewException(past);
            return new(outputs, code, inputs);
        }
    }
}
