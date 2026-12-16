// SPDX-License-Identifier: GPL-3.0-or-later
using System.Buffers.Binary;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// A solver of a state's KIR1 program of the tests' own, by the C# reference semantics
/// (<see cref="IrMath"/>): the slots as registers (an i32 as its double), every f64 load and input
/// flushed as it is read, the stores applied after the last instruction (loads see the state as
/// the entry started).
/// </summary>
static class Kir1State
{
    /// <summary>Runs the one entry of <paramref name="code"/> on <paramref name="state"/> (changed in place) with the inputs' values.</summary>
    public static void Run(IReadOnlyList<byte> code, double[] state, IReadOnlyList<double> inputs)
    {
        var bytes = code.ToArray();
        int at = 4;
        int U16() => BinaryPrimitives.ReadUInt16LittleEndian(bytes.AsSpan((at += 2) - 2));
        int slots = U16();
        var types = bytes.AsSpan(at, slots).ToArray().Select(t => (IrType)t).ToArray();
        at += slots;
        if (slots != state.Length) throw new ArgumentException($"{slots} slots, a state of {state.Length}");
        if (U16() != inputs.Count) throw new ArgumentException("another count of inputs");
        int constants = (int)BinaryPrimitives.ReadUInt32LittleEndian(bytes.AsSpan((at += 4) - 4));
        var table = new long[constants];
        for (int i = 0; i < constants; i++) table[i] = BinaryPrimitives.ReadInt64LittleEndian(bytes.AsSpan((at += 8) - 8));
        if (U16() != 1) throw new ArgumentException("not one entry");
        at += 1 + bytes[at];
        int count = (int)BinaryPrimitives.ReadUInt32LittleEndian(bytes.AsSpan((at += 4) - 4));
        var registers = new List<double>(count);
        var stores = new List<(int Slot, double Value)>();
        for (int n = 0; n < count; n++, at += 8)
        {
            var op = (IrOp)bytes[at];
            var type = (IrType)bytes[at + 1];
            int a = BinaryPrimitives.ReadUInt16LittleEndian(bytes.AsSpan(at + 2));
            int b = BinaryPrimitives.ReadUInt16LittleEndian(bytes.AsSpan(at + 4));
            int c = BinaryPrimitives.ReadUInt16LittleEndian(bytes.AsSpan(at + 6));
            switch (op)
            {
                case IrOp.Const: registers.Add(IrMath.Constant(type, table[a])); break;
                case IrOp.Load: registers.Add(types[a] == IrType.F64 ? IrMath.Flush(state[a]) : state[a]); break;
                case IrOp.Input: registers.Add(IrMath.Flush(inputs[a])); break;
                case IrOp.Store: stores.Add((a, registers[b])); break;
                default:
                    registers.Add(IrMath.Apply(op, type, registers[a], registers.ElementAtOrDefault(b), registers.ElementAtOrDefault(c)));
                    break;
            }
        }
        foreach (var (slot, value) in stores) state[slot] = value;
    }
}
