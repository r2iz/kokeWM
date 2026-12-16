// SPDX-License-Identifier: MIT
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace Koke.Policy.Translate
{
    /// <summary>A KIR1 value type (the type byte).</summary>
    enum Ty : byte
    {
        F64 = 0,
        I32 = 1,
        Bool = 2,
    }

    /// <summary>KIR1's op codes (koke-ir's data/kir1-ops.txt; the SDK's IrOp).</summary>
    static class Op
    {
        public const int Const = 1, Load = 2, Input = 3, Store = 4;
        public const int Add = 10, Sub = 11, Mul = 12, Div = 13, Neg = 14, Rem = 15;
        public const int Lt = 20, Le = 21, Eq = 22, Ne = 23;
        public const int And = 30, Or = 31, Not = 32;
        public const int Select = 40;
        public const int Sqrt = 50, Hypot = 51, Abs = 52, Min = 53, Max = 54, Floor = 55, Sin = 56, Cos = 57, Exp = 58;
        public const int Tan = 59, Atan2 = 60, RoundEven = 61, RoundAway = 62, RemEuclid = 63, Clamp = 64;
        public const int I2F = 70;
    }

    /// <summary>One scalar of the symbolic run: a constant the translator knows, or a raw instruction's value.</summary>
    readonly struct Lane
    {
        Lane(Ty type, bool isConst, long bits, int id)
        {
            T = type;
            IsConst = isConst;
            Bits = bits;
            Id = id;
        }

        public Ty T { get; }

        public bool IsConst { get; }

        /// <summary>A constant's value: an f64's bits, an i32, a bool's 0 or 1.</summary>
        public long Bits { get; }

        /// <summary>A raw instruction's index.</summary>
        public int Id { get; }

        public double F => BitConverter.Int64BitsToDouble(Bits);

        public static Lane K(Ty type, long bits) => new Lane(type, true, bits, -1);

        public static Lane Of(double value) => K(Ty.F64, BitConverter.DoubleToInt64Bits(Flush(value)));

        public static Lane Of(int value) => K(Ty.I32, value);

        public static Lane Of(bool value) => K(Ty.Bool, value ? 1 : 0);

        public static Lane Raw(Ty type, int id) => new Lane(type, false, 0, id);

        public bool Same(Lane other) => T == other.T && IsConst == other.IsConst && (IsConst ? Bits == other.Bits : Id == other.Id);

        /// <summary>KIR1's flush: a subnormal is 0 with its sign (m7-plan 4.3).</summary>
        public static double Flush(double value)
        {
            long bits = BitConverter.DoubleToInt64Bits(value);
            return (bits & 0x7ff0_0000_0000_0000L) == 0 ? BitConverter.Int64BitsToDouble(bits & long.MinValue) : value;
        }
    }

    /// <summary>
    /// The raw instructions of one entry as the symbolic run writes them, and its constants: what
    /// the SDK replays through its encoder (which folds, shares and drops what no store needs).
    /// </summary>
    sealed class RawCode
    {
        readonly List<(byte Op, byte Type, int A, int B, int C)> _code = new List<(byte, byte, int, int, int)>();
        readonly List<long> _constants = new List<long>();
        readonly Dictionary<(Ty, long), int> _constantAt = new Dictionary<(Ty, long), int>();
        readonly CompileBudget _compile;

        public RawCode(CompileBudget compile)
        {
            _compile = compile;
        }

        public int Count => _code.Count;

        public int Emit(int op, Ty type, int a, int b, int c, Microsoft.CodeAnalysis.IOperation? at)
        {
            if (_code.Count >= Budget.RawInstructions)
                throw new Refusal(Diags.TooLarge, at, $"more than {Budget.RawInstructions} raw instructions");
            _compile.Raw(at);
            _code.Add(((byte)op, (byte)type, a, b, c));
            return _code.Count - 1;
        }

        /// <summary>The instruction of a lane's value (a constant is written once).</summary>
        public int Of(Lane lane, Microsoft.CodeAnalysis.IOperation? at)
        {
            if (!lane.IsConst) return lane.Id;
            if (_constantAt.TryGetValue((lane.T, lane.Bits), out int id)) return id;
            _constants.Add(lane.Bits);
            id = Emit(Op.Const, lane.T, _constants.Count - 1, 0, 0, at);
            _constantAt[(lane.T, lane.Bits)] = id;
            return id;
        }

        /// <summary>The entry as the payload holds it (Koke.Policy.Sdk's SimulationPrograms.Replay).</summary>
        public void WriteTo(BinaryWriter w, string name)
        {
            Payload.Str8(w, name);
            w.Write((uint)_constants.Count);
            foreach (long k in _constants) w.Write(k);
            w.Write((uint)_code.Count);
            foreach (var (op, type, a, b, c) in _code)
            {
                w.Write(op);
                w.Write(type);
                w.Write(a);
                w.Write(b);
                w.Write(c);
            }
        }
    }

    /// <summary>The payload of a simulation's generated code: its slots, config paths and entries, as one base64 string.</summary>
    static class Payload
    {
        public static string Of(IReadOnlyList<(Ty Type, string Name)> slots, IReadOnlyList<string> configs, IReadOnlyList<(string Name, RawCode Code)> entries)
        {
            using (var bytes = new MemoryStream())
            {
                using (var w = new BinaryWriter(bytes, Encoding.UTF8, leaveOpen: true))
                {
                    w.Write(Encoding.ASCII.GetBytes("KSP1"));
                    w.Write((ushort)slots.Count);
                    foreach (var (type, name) in slots)
                    {
                        w.Write((byte)(type == Ty.F64 ? 0 : 1));
                        Str8(w, name);
                    }
                    w.Write((ushort)configs.Count);
                    foreach (var path in configs)
                    {
                        var text = Encoding.UTF8.GetBytes(path);
                        w.Write((ushort)text.Length);
                        w.Write(text);
                    }
                    w.Write((byte)entries.Count);
                    foreach (var (name, code) in entries) code.WriteTo(w, name);
                }
                return Convert.ToBase64String(bytes.ToArray());
            }
        }

        /// <summary>The payload of an overview frame program (Koke.Policy.Sdk's OverviewPrograms.Replay): its outputs' names, its extra inputs, its one entry, frame.</summary>
        public static string OfOverview(IReadOnlyList<string> outputs, IReadOnlyList<(byte Kind, string Path, int Place)> extras, RawCode frame)
        {
            using (var bytes = new MemoryStream())
            {
                using (var w = new BinaryWriter(bytes, Encoding.UTF8, leaveOpen: true))
                {
                    w.Write(Encoding.ASCII.GetBytes("KOP1"));
                    w.Write((ushort)outputs.Count);
                    foreach (var name in outputs) Str8(w, name);
                    w.Write((ushort)extras.Count);
                    foreach (var (kind, path, place) in extras)
                    {
                        w.Write(kind);
                        if (kind == 0)
                        {
                            var text = Encoding.UTF8.GetBytes(path);
                            w.Write((ushort)text.Length);
                            w.Write(text);
                        }
                        else
                        {
                            w.Write((ushort)place);
                        }
                    }
                    w.Write((byte)1);
                    frame.WriteTo(w, "frame");
                }
                return Convert.ToBase64String(bytes.ToArray());
            }
        }

        public static void Str8(BinaryWriter w, string text)
        {
            var bytes = Encoding.UTF8.GetBytes(text);
            if (bytes.Length > 255) Array.Resize(ref bytes, 255);
            w.Write((byte)bytes.Length);
            w.Write(bytes);
        }
    }
}
