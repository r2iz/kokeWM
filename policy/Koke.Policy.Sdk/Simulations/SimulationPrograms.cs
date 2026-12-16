// SPDX-License-Identifier: MIT
using System.Buffers.Binary;
using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Text;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Sdk.Simulations;

/// <summary>The inputs of a simulation's entries (the contract's SimulationSymbol, freeze table 1.3).</summary>
enum SimulationSymbolCode
{
    RestLeft = 1,
    RestTop = 2,
    RestRight = 3,
    RestBottom = 4,
    AnchorX = 5,
    AnchorY = 6,
    PointerX = 7,
    PointerY = 8,
    PointerVelocityX = 9,
    PointerVelocityY = 10,
    Dt = 11,
    Scale = 12,
}

/// <summary>A value a simulation's entry reads from outside: one of its symbols or a config value.</summary>
sealed record SimulationLeaf(IrInput Input) : IrLeaf(IrPhase.Frame);

/// <summary>A simulation's translated programs: its slots (f64 first, then i32) and one KIR1 program per entry it has.</summary>
sealed record SimulationProgramSet(int F64Slots, int I32Slots, IReadOnlyList<string> SlotNames, IReadOnlyDictionary<string, IrProgramDecl> Entries);

/// <summary>A simulation that cannot be declared: its compile ran no translator, or a program is past kokeWM's caps.</summary>
public sealed class SimulationException(string message, Exception? inner = null) : Exception(message, inner);

/// <summary>
/// The translated programs of the simulations of a policy's compile (m7-plan 4.3): the
/// translator's generated code registers each simulation's raw instructions as it loads
/// (<see cref="Register"/>); the SDK replays them through its one encoder the first time they are
/// asked for, so that what kokeWM gets is folded, shared and checked as an effect's program is.
/// </summary>
public static class SimulationPrograms
{
    /// <summary>The most slots of a simulation's state (the freeze table 1.7).</summary>
    public const int MaxSlots = 1024;

    /// <summary>The highest weighted cost of a step program (DeclarationLimits.simulation_step_cost).</summary>
    public const int MaxStepCost = 4096;

    /// <summary>The highest weighted cost of an event entry's program: init, grab, drag, release, resize, scale, jump (simulation_event_cost).</summary>
    public const int MaxEventCost = 8192;

    // Weak by the type: a generation the host lets go unloads (its leak count, ADR-023 decision 5).
    static readonly ConditionalWeakTable<Type, string> s_payloads = new();
    static readonly ConditionalWeakTable<Type, Lazy<SimulationProgramSet>> s_programs = new();

    /// <summary>Called by the translator's generated code only, as its module loads.</summary>
    [EditorBrowsable(EditorBrowsableState.Never)]
    public static void Register(Type simulation, string payload)
    {
        ArgumentNullException.ThrowIfNull(simulation);
        ArgumentNullException.ThrowIfNull(payload);
        s_payloads.AddOrUpdate(simulation, payload);
    }

    /// <summary>The programs of <paramref name="simulation"/>, replayed once.</summary>
    /// <exception cref="SimulationException">Its compile ran no translator, or a program is past kokeWM's caps.</exception>
    internal static SimulationProgramSet Of(Type simulation)
    {
        RuntimeHelpers.RunModuleConstructor(simulation.Module.ModuleHandle);
        if (!s_payloads.TryGetValue(simulation, out var payload))
            throw new SimulationException($"{simulation.Name} has no translated programs: its compile ran no translator (kokeWM's compiles run Koke.Policy.Translate)");
        string name = simulation.Name;
        return s_programs.GetValue(simulation, _ => new Lazy<SimulationProgramSet>(() => Replay(payload, name))).Value;
    }

    /// <summary>
    /// Replays a payload: base64 of <c>"KSP1"</c>; u16 slot count and per slot its type byte (0 f64,
    /// 1 i32) and a u8-length UTF-8 name; u16 config path count and per path a u16-length UTF-8
    /// path; u8 entry count and per entry a u8-length name, u32 constant count and i64 bits each,
    /// u32 raw instruction count and per instruction its op, type and three i32 operands. A raw
    /// operand names an earlier raw instruction; a load's names a slot, a const's a constant, an
    /// input's a symbol (0 is SimulationSymbol 1) or, from 12, a config path, and a store's a slot
    /// and its value.
    /// </summary>
    /// <exception cref="SimulationException">The payload is not one, or a program is past kokeWM's caps.</exception>
    internal static SimulationProgramSet Replay(string payload, string where = "a simulation")
    {
        byte[] bytes;
        try
        {
            bytes = Convert.FromBase64String(payload);
        }
        catch (FormatException e)
        {
            throw new SimulationException($"{where}'s translated programs are no payload of this SDK's translator", e);
        }
        try
        {
            return new Reader(bytes, where).Read();
        }
        catch (Exception e) when (e is ArgumentException or IndexOutOfRangeException or InvalidOperationException or OverflowException or FormatException)
        {
            throw new SimulationException($"{where}'s translated programs are no payload of this SDK's translator: {e.Message}", e);
        }
    }

    sealed class Reader(byte[] bytes, string where)
    {
        const int Symbols = 12;
        int _at;

        int U8() => bytes[_at++];

        int U16() => BinaryPrimitives.ReadUInt16LittleEndian(bytes.AsSpan((_at += 2) - 2));

        int I32() => BinaryPrimitives.ReadInt32LittleEndian(bytes.AsSpan((_at += 4) - 4));

        int Count() => checked((int)BinaryPrimitives.ReadUInt32LittleEndian(bytes.AsSpan((_at += 4) - 4)));

        string Text(int length) => Encoding.UTF8.GetString(bytes.AsSpan((_at += length) - length, length));

        public SimulationProgramSet Read()
        {
            if (!bytes.AsSpan(0, 4).SequenceEqual("KSP1"u8)) throw new FormatException("no KSP1");
            _at = 4;
            int slotCount = U16();
            var types = new List<IrType>();
            var names = new List<string>();
            for (int i = 0; i < slotCount; i++)
            {
                types.Add(U8() switch { 0 => IrType.F64, 1 => IrType.I32, var t => throw new FormatException($"slot type {t}") });
                names.Add(Text(U8()));
            }
            int f64 = types.TakeWhile(t => t == IrType.F64).Count();
            if (types.Skip(f64).Any(t => t != IrType.I32)) throw new FormatException("an f64 slot after an i32 one");
            if (slotCount > MaxSlots)
                throw new SimulationException($"{where}'s state has {slotCount} slots, more than kokeWM's {MaxSlots}");
            var configs = new List<string>();
            for (int i = U16(); i > 0; i--) configs.Add(Text(U16()));
            var entries = new SortedDictionary<string, IrProgramDecl>(StringComparer.Ordinal);
            for (int e = U8(); e > 0; e--)
            {
                string name = Text(U8());
                try
                {
                    entries.Add(name, Entry(name, types, configs));
                }
                catch (EffectException past)
                {
                    throw new SimulationException($"{where}'s {name} program is past kokeWM's caps: {past.Message}", past);
                }
            }
            if (_at != bytes.Length) throw new FormatException("bytes after the last entry");
            return new(f64, slotCount - f64, names, entries);
        }

        IrProgramDecl Entry(string name, List<IrType> slots, List<string> configs)
        {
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
                    case IrOp.Load:
                        if (slots[a] != type) throw new FormatException($"a load of slot {a} as {type}");
                        nodes[n] = builder.Load(a, type);
                        break;
                    case IrOp.Input:
                        IrInput input = a < Symbols ? new IrInput.Simulation((SimulationSymbolCode)(a + 1)) : new IrInput.Config(configs[a - Symbols]);
                        nodes[n] = builder.Read(new SimulationLeaf(input));
                        break;
                    case IrOp.Store:
                        stores[a] = Earlier(b);
                        nodes[n] = -1;
                        break;
                    default:
                        int operands = IrOpTable.Rows.Single(r => r.Code == (byte)op).Operands;
                        nodes[n] = builder.Apply(op, Earlier(a), operands > 1 ? Earlier(b) : -1, operands > 2 ? Earlier(c) : -1);
                        break;
                }
            }
            var changed = stores.Where(s => builder.LoadOf(s.Value) != s.Key).Select(s => (s.Key, s.Value)).ToList();
            var (code, inputs) = builder.EncodeState(name, slots, changed, node => builder.LeafOf(node) is SimulationLeaf leaf ? leaf.Input : null);
            Check(name, code, inputs);
            return new(code, [.. inputs]);
        }

        void Check(string entry, UiList<byte> code, IReadOnlyList<IrInput> inputs)
        {
            if (code.Count > EffectRecorder.MaxProgramBytes)
                throw new SimulationException($"{where}'s {entry} program is {code.Count} bytes, more than {EffectRecorder.MaxProgramBytes}");
            if (inputs.Count > EffectRecorder.MaxProgramInputs)
                throw new SimulationException($"{where}'s {entry} program reads {inputs.Count} inputs, more than {EffectRecorder.MaxProgramInputs}");
            int cap = entry == "step" ? MaxStepCost : MaxEventCost;
            var cost = IrCost.Of(code);
            if (cost.Units <= cap) return;
            var (op, type, count, _) = cost.ByOp[0];
            throw new SimulationException(
                $"{where}'s {entry} program costs {cost.Units} units, more than kokeWM's {cap} for a simulation's {entry} " +
                $"(each op weighs its worst time in adds: here {count} {IrOpTable.Mnemonic(op)} at {IrOpTable.Weight(op, type)} units each)");
        }
    }
}
