// SPDX-License-Identifier: MIT
using System.Text;

namespace Koke.Policy.Sdk.Effects;

/// <summary>A value's type in KIR1 (the type byte).</summary>
enum IrType : byte
{
    F64 = 0,
    I32 = 1,
    Bool = 2,
}

/// <summary>KIR1's ops by their codes (koke-ir's table; frozen with stage 4).</summary>
enum IrOp : byte
{
    Const = 1,
    Load = 2,
    Input = 3,
    Store = 4,
    Add = 10,
    Sub = 11,
    Mul = 12,
    Div = 13,
    Neg = 14,
    Rem = 15,
    Lt = 20,
    Le = 21,
    Eq = 22,
    Ne = 23,
    And = 30,
    Or = 31,
    Not = 32,
    Select = 40,
    Sqrt = 50,
    Hypot = 51,
    Abs = 52,
    Min = 53,
    Max = 54,
    Floor = 55,
    Sin = 56,
    Cos = 57,
    Exp = 58,
    Tan = 59,
    Atan2 = 60,
    RoundEven = 61,
    RoundAway = 62,
    RemEuclid = 63,
    Clamp = 64,
    I2F = 70,
}

/// <summary>
/// When a recorded value is known (m7-plan 4.4): from constants and config values alone
/// (<see cref="Any"/>), once when its use starts (<see cref="Start"/>), or anew every frame
/// (<see cref="Frame"/>). An operation is as late as its latest operand.
/// </summary>
enum IrPhase : byte
{
    Any = 0,
    Start = 1,
    Frame = 2,
}

/// <summary>A value a recording reads from outside (a symbol kokeWM gives): the recorder's kinds name what it is.</summary>
abstract record IrLeaf(IrPhase Phase);

/// <summary>
/// The one encoder of KIR1 (m7-plan 4.2, 4.3): values recorded as nodes in the order they are
/// made (so that every operand comes before its use), the same node for the same operation on
/// the same operands, and constants folded only where IEEE's result is exact and is what kokeWM
/// computes (never <c>0 + x</c>, which turns -0 into +0, nor a transcendental function), by
/// KIR1's meaning (<see cref="IrMath"/>, the flush of subnormals too). It takes koke-ir's ops and
/// types (<see cref="IrOpTable"/>), an i32 division only by a constant other than 0 and -1.
/// <see cref="Encode{T}"/> writes the program of one entry that stores some of the nodes.
/// Symbolic values (<see cref="Sym"/>, <see cref="SymBool"/>) record into the builder of the
/// Build that runs on this thread (<see cref="Recording{T}"/>); one made by
/// <see cref="Evaluating"/> computes them instead.
/// </summary>
sealed class IrBuilder
{
    /// <summary>The most distinct values one recording holds (two programs of at most 64 KiB each hold fewer).</summary>
    public const int MaxNodes = 16_384;

    /// <summary>The most operations one recording runs, folded ones too (a loop of a Build that never ends stops here).</summary>
    public const int MaxRecorded = 1 << 20;

    [ThreadStatic]
    static IrBuilder? s_current;

    readonly record struct Node(IrOp Op, IrType Type, int A, int B, int C, long Bits, IrLeaf? Leaf);

    readonly List<Node> _nodes = [];
    readonly List<IrPhase> _phases = [];
    readonly Dictionary<Node, int> _index = [];
    readonly Func<IrLeaf, double>? _evaluate;
    int _recorded;

    /// <summary>A builder that records.</summary>
    public IrBuilder()
    {
    }

    IrBuilder(Func<IrLeaf, double> evaluate) => _evaluate = evaluate;

    /// <summary>
    /// A builder that evaluates instead of recording (the C# reference evaluation of a Build, the
    /// E0/E1 join of m7-plan 4.3): every leaf is the constant <paramref name="value"/> gives it,
    /// and every operation folds by KIR1's meaning (<see cref="IrMath"/>), the transcendental
    /// functions too, so that each value is a constant.
    /// </summary>
    public static IrBuilder Evaluating(Func<IrLeaf, double> value) => new(value ?? throw new ArgumentNullException(nameof(value)));

    /// <summary>The builder of the Build that runs on this thread.</summary>
    /// <exception cref="EffectException">No Build runs.</exception>
    public static IrBuilder Current => s_current ?? throw new EffectException(
        "a symbolic value exists only while an effect's Build runs: not in a static initializer, a field kept for later or a callback");

    /// <summary>Whether <paramref name="builder"/> is the one recording on this thread.</summary>
    public static bool IsRecording(IrBuilder builder) => ReferenceEquals(s_current, builder);

    /// <summary>Runs <paramref name="run"/> with <paramref name="builder"/> recording on this thread.</summary>
    public static T Recording<T>(IrBuilder builder, Func<T> run)
    {
        var before = s_current;
        s_current = builder;
        try
        {
            return run();
        }
        finally
        {
            s_current = before;
        }
    }

    public IrType TypeOf(int node) => _nodes[node].Type;

    public IrPhase PhaseOf(int node) => _phases[node];

    /// <summary>What <paramref name="node"/> reads from outside, when it is a leaf.</summary>
    public IrLeaf? LeafOf(int node) => _nodes[node].Leaf;

    /// <summary>The operands of <paramref name="node"/> (none of a constant or a leaf).</summary>
    public IEnumerable<int> OperandsOf(int node)
    {
        var n = _nodes[node];
        if (n.A >= 0) yield return n.A;
        if (n.B >= 0) yield return n.B;
        if (n.C >= 0) yield return n.C;
    }

    /// <summary>The constant's bits when <paramref name="node"/> is a constant.</summary>
    public bool IsConstant(int node, out long bits)
    {
        bits = _nodes[node].Bits;
        return _nodes[node].Op == IrOp.Const;
    }

    /// <summary>The f64 constant <paramref name="value"/> (flushed: a subnormal is 0).</summary>
    public int Constant(double value) =>
        Intern(new Node(IrOp.Const, IrType.F64, -1, -1, -1, BitConverter.DoubleToInt64Bits(IrMath.Flush(value)), null), IrPhase.Any);

    /// <summary>The i32 constant <paramref name="value"/>.</summary>
    public int ConstantI32(int value) => Intern(new Node(IrOp.Const, IrType.I32, -1, -1, -1, value, null), IrPhase.Any);

    /// <summary>The bool constant <paramref name="value"/>.</summary>
    public int Constant(bool value) => Intern(new Node(IrOp.Const, IrType.Bool, -1, -1, -1, value ? 1 : 0, null), IrPhase.Any);

    /// <summary>The value of state slot <paramref name="slot"/>, of <paramref name="type"/>, as the entry started (a simulation's state).</summary>
    public int Load(int slot, IrType type) => Intern(new Node(IrOp.Load, type, -1, -1, -1, slot, null), IrPhase.Frame);

    /// <summary>The slot <paramref name="node"/> loads, or -1 when it is no load.</summary>
    public int LoadOf(int node) => _nodes[node].Op == IrOp.Load ? (int)_nodes[node].Bits : -1;

    /// <summary>The f64 that <paramref name="leaf"/> names (when evaluating, the constant it has).</summary>
    public int Read(IrLeaf leaf) => _evaluate is { } value
        ? Constant(value(leaf))
        : Intern(new Node(IrOp.Input, IrType.F64, -1, -1, -1, 0, leaf), leaf.Phase);

    /// <summary>
    /// The value of <paramref name="op"/> on its operands, of the types koke-ir takes: the
    /// arithmetic's two of one type (f64, or i32 for add, sub, mul, div, neg and rem), the
    /// functions' f64, the compares' two of one type (not bool for lt and le), the logic's bool,
    /// a select's bool and two of one type, and i2f's i32.
    /// </summary>
    /// <exception cref="EffectException">The recording ran past <see cref="MaxRecorded"/> operations or <see cref="MaxNodes"/> values, or an i32 division or remainder has a divisor kokeWM refuses (not a constant, or 0 or -1).</exception>
    /// <exception cref="InvalidOperationException">The operands are not of those types.</exception>
    public int Apply(IrOp op, int a, int b = -1, int c = -1)
    {
        if (++_recorded > MaxRecorded)
            throw new EffectException($"an effect's Build runs more than {MaxRecorded} operations on symbolic values (a loop that does not end?)");
        var type = ResultOf(op, a, b, c);
        if (op is IrOp.Div or IrOp.Rem && type == IrType.I32) CheckDivisor(b);
        if (Fold(op, type, a, b, c) is int folded) return folded;
        var phase = _phases[a];
        if (b >= 0 && _phases[b] > phase) phase = _phases[b];
        if (c >= 0 && _phases[c] > phase) phase = _phases[c];
        return Intern(new Node(op, type, a, b, c, 0, null), phase);
    }

    int Intern(Node node, IrPhase phase)
    {
        if (_index.TryGetValue(node, out int at)) return at;
        if (_nodes.Count >= MaxNodes)
            throw new EffectException($"an effect's Build records more than {MaxNodes} distinct symbolic values");
        _nodes.Add(node);
        _phases.Add(phase);
        _index[node] = _nodes.Count - 1;
        return _nodes.Count - 1;
    }

    void CheckDivisor(int divisor)
    {
        if (!IsConstant(divisor, out long bits))
            throw new EffectException("an i32 division or remainder takes a constant divisor (kokeWM refuses one it knows only when the program runs)");
        if (!IrMath.TakesDivisor((int)bits))
            throw new EffectException($"an i32 division or remainder by a divisor of {bits}, which kokeWM refuses (i32.MinValue / -1 throws in C#; write x / -1 as -x)");
    }

    IrType ResultOf(IrOp op, int a, int b, int c)
    {
        IrType Of(int n) => n >= 0 ? _nodes[n].Type : throw new InvalidOperationException($"{op} lacks an operand");
        bool Is(IrType type, params ReadOnlySpan<int> operands)
        {
            foreach (int n in operands)
            {
                if (Of(n) != type) return false;
            }
            return true;
        }
        bool Number(int n) => Of(n) is IrType.F64 or IrType.I32;
        var (result, fits) = op switch
        {
            IrOp.Add or IrOp.Sub or IrOp.Mul or IrOp.Div => (Of(a), Number(a) && Of(b) == Of(a)),
            IrOp.Neg => (Of(a), Number(a)),
            IrOp.Rem => (IrType.I32, Is(IrType.I32, a, b)),
            IrOp.I2F => (IrType.F64, Is(IrType.I32, a)),
            IrOp.Min or IrOp.Max or IrOp.Hypot or IrOp.Atan2 or IrOp.RemEuclid => (IrType.F64, Is(IrType.F64, a, b)),
            IrOp.Sqrt or IrOp.Abs or IrOp.Floor or IrOp.Sin or IrOp.Cos or IrOp.Exp or IrOp.Tan or IrOp.RoundEven or IrOp.RoundAway =>
                (IrType.F64, Is(IrType.F64, a)),
            IrOp.Clamp => (IrType.F64, Is(IrType.F64, a, b, c)),
            IrOp.Lt or IrOp.Le => (IrType.Bool, Number(a) && Of(b) == Of(a)),
            IrOp.Eq or IrOp.Ne => (IrType.Bool, Of(a) == Of(b)),
            IrOp.And or IrOp.Or => (IrType.Bool, Is(IrType.Bool, a, b)),
            IrOp.Not => (IrType.Bool, Is(IrType.Bool, a)),
            IrOp.Select => (Of(b), Is(IrType.Bool, a) && Of(b) == Of(c)),
            _ => (IrType.F64, false),
        };
        return fits ? result : throw new InvalidOperationException($"{op} on operands of the wrong types");
    }

    static readonly long One = BitConverter.DoubleToInt64Bits(1.0);
    static readonly long NegativeZero = BitConverter.DoubleToInt64Bits(-0.0);

    // A register's value of a constant node (an i32 as its double, a bool 0 or 1).
    double Register(int node) => _nodes[node].Type == IrType.F64 ? BitConverter.Int64BitsToDouble(_nodes[node].Bits) : _nodes[node].Bits;

    int Constant(IrType type, double register) => type switch
    {
        IrType.F64 => Constant(register),
        IrType.I32 => ConstantI32((int)register),
        _ => Constant(register != 0),
    };

    // The functions kokeWM computes with its libm: never folded when recording. hypot is
    // koke-ir's own algorithm, which IrMath computes bit for bit: folded.
    static bool Transcendental(IrOp op) => op is IrOp.Sin or IrOp.Cos or IrOp.Tan or IrOp.Exp or IrOp.Atan2;

    // The folded value of `op`, or null to record it: exact IEEE results and identities only.
    int? Fold(IrOp op, IrType type, int a, int b, int c)
    {
        bool ka = IsConstant(a, out long ba);
        long bb = 0;
        bool kb = b >= 0 && IsConstant(b, out bb);
        if (ka && (b < 0 || kb) && (c < 0 || IsConstant(c, out _)) && (_evaluate is not null || !Transcendental(op)))
            return Constant(type, IrMath.Apply(op, type, Register(a), b >= 0 ? Register(b) : 0, c >= 0 ? Register(c) : 0));
        switch (op)
        {
            case IrOp.Not when _nodes[a].Op == IrOp.Not: return _nodes[a].A;
            case IrOp.And when ka: return ba != 0 ? b : a;
            case IrOp.And when kb: return bb != 0 ? a : b;
            case IrOp.Or when ka: return ba != 0 ? a : b;
            case IrOp.Or when kb: return bb != 0 ? b : a;
            case IrOp.Select when ka: return ba != 0 ? b : c;
            case IrOp.Select when b == c: return b;
            // x·1, 1·x, x/1, x − (+0), x + (−0) and (−0) + x are x itself for every x the
            // solver holds (it holds no subnormal); 0 + x is not (−0 + 0 is +0). The bits of
            // 1.0 and -0.0 are no i32's, and an i32 x − 0 is x.
            case IrOp.Mul when kb && bb == One: return a;
            case IrOp.Mul when ka && ba == One: return b;
            case IrOp.Div when kb && bb == One: return a;
            case IrOp.Sub when kb && bb == 0: return a;
            case IrOp.Add when kb && bb == NegativeZero: return a;
            case IrOp.Add when ka && ba == NegativeZero: return b;
        }
        return null;
    }

    /// <summary>
    /// The KIR1 program of one entry, <paramref name="entry"/>, that stores
    /// <paramref name="stored"/> (slot i the node at i, every slot an f64: a bool is stored as 1
    /// or 0, an i32 as its double), and what it reads: the nodes <paramref name="readAs"/> names
    /// an input for (a leaf must be one) are its inputs, in the order the program first reads them
    /// (a bool input is read as an f64 other than 0). Only what the stores need is written, in the
    /// order it was recorded.
    /// </summary>
    /// <exception cref="EffectException">The program holds more than KIR1's 65535 values.</exception>
    public (UiList<byte> Code, IReadOnlyList<T> Inputs) Encode<T>(string entry, IReadOnlyList<int> stored, Func<int, T?> readAs)
        where T : class
    {
        var slots = Enumerable.Repeat(IrType.F64, stored.Count).ToList();
        return Write(entry, slots, [.. stored.Select((node, slot) => (slot, node))], readAs, asF64: true);
    }

    /// <summary>
    /// The KIR1 program of one entry of a state (a simulation's), <paramref name="entry"/>, over
    /// slots of <paramref name="slots"/>' types: it stores each of <paramref name="stores"/>' nodes
    /// into its slot (of the slot's type), in the order given, and reads its inputs as
    /// <see cref="Encode{T}"/> does; its loads read the state as the entry started.
    /// </summary>
    /// <exception cref="EffectException">The program holds more than KIR1's 65535 values.</exception>
    /// <exception cref="InvalidOperationException">A node is not of its slot's type.</exception>
    public (UiList<byte> Code, IReadOnlyList<T> Inputs) EncodeState<T>(
        string entry, IReadOnlyList<IrType> slots, IReadOnlyList<(int Slot, int Node)> stores, Func<int, T?> readAs)
        where T : class
    {
        foreach (var (slot, node) in stores)
        {
            if (_nodes[node].Type != slots[slot])
                throw new InvalidOperationException($"a {_nodes[node].Type} value stored into the {slots[slot]} slot {slot}");
        }
        return Write(entry, slots, stores, readAs, asF64: false);
    }

    (UiList<byte> Code, IReadOnlyList<T> Inputs) Write<T>(
        string entry, IReadOnlyList<IrType> slots, IReadOnlyList<(int Slot, int Node)> stores, Func<int, T?> readAs, bool asF64)
        where T : class
    {
        var live = new bool[_nodes.Count];
        var asInput = new T?[_nodes.Count];
        var pending = new Stack<int>(stores.Select(s => s.Node));
        while (pending.TryPop(out int n))
        {
            if (live[n]) continue;
            live[n] = true;
            if (readAs(n) is { } input)
            {
                asInput[n] = input;
                continue;
            }
            var node = _nodes[n];
            if (node.Op == IrOp.Input) throw new InvalidOperationException($"{node.Leaf} is no input of the {entry} program");
            foreach (int operand in (ReadOnlySpan<int>)[node.A, node.B, node.C])
            {
                if (operand >= 0) pending.Push(operand);
            }
        }
        var writer = new Writer<T>();
        var registers = new int[_nodes.Count];
        for (int n = 0; n < _nodes.Count; n++)
        {
            if (!live[n]) continue;
            var node = _nodes[n];
            if (asInput[n] is { } input)
            {
                int read = writer.Input(input);
                registers[n] = node.Type == IrType.Bool ? writer.Op(IrOp.Ne, IrType.Bool, read, writer.Const(IrType.F64, 0), 0) : read;
            }
            else if (node.Op == IrOp.Const)
            {
                registers[n] = writer.Const(node.Type, node.Bits);
            }
            else if (node.Op == IrOp.Load)
            {
                registers[n] = writer.Op(IrOp.Load, node.Type, (int)node.Bits, 0, 0);
            }
            else
            {
                registers[n] = writer.Op(node.Op, node.Type, registers[node.A], node.B >= 0 ? registers[node.B] : 0, node.C >= 0 ? registers[node.C] : 0);
            }
        }
        var values = stores.Select(s => !asF64 ? registers[s.Node] : _nodes[s.Node].Type switch
        {
            IrType.Bool => writer.Op(IrOp.Select, IrType.F64, registers[s.Node], writer.Const(IrType.F64, One), writer.Const(IrType.F64, 0)),
            IrType.I32 => writer.Op(IrOp.I2F, IrType.F64, registers[s.Node], 0, 0),
            _ => registers[s.Node],
        }).ToList();
        for (int i = 0; i < stores.Count; i++) writer.Store(stores[i].Slot, slots[stores[i].Slot], values[i]);
        return (writer.Finish(entry, slots), writer.Inputs);
    }

    /// <summary>One program's tables and instructions as they are written (koke-ir's crate documents the layout).</summary>
    sealed class Writer<T>
        where T : class
    {
        readonly List<T> _inputs = [];
        readonly Dictionary<T, int> _inputAt = [];
        readonly List<long> _constants = [];
        readonly Dictionary<long, int> _constantAt = [];
        readonly Dictionary<(IrType, long), int> _constantRegister = [];
        readonly List<(IrOp Op, IrType Type, int A, int B, int C)> _instructions = [];
        int _values;

        public IReadOnlyList<T> Inputs => _inputs;

        public int Input(T input)
        {
            if (!_inputAt.TryGetValue(input, out int at))
            {
                at = _inputs.Count;
                _inputs.Add(input);
                _inputAt[input] = at;
            }
            return Op(IrOp.Input, IrType.F64, at, 0, 0);
        }

        public int Const(IrType type, long bits)
        {
            if (_constantRegister.TryGetValue((type, bits), out int register)) return register;
            if (!_constantAt.TryGetValue(bits, out int at))
            {
                at = _constants.Count;
                _constants.Add(bits);
                _constantAt[bits] = at;
            }
            return _constantRegister[(type, bits)] = Op(IrOp.Const, type, at, 0, 0);
        }

        public int Op(IrOp op, IrType type, int a, int b, int c)
        {
            _instructions.Add((op, type, Operand(a), Operand(b), Operand(c)));
            return _values++;
        }

        public void Store(int slot, IrType type, int value) => _instructions.Add((IrOp.Store, type, Operand(slot), Operand(value), 0));

        static int Operand(int value) => value <= ushort.MaxValue
            ? value
            : throw new EffectException($"an effect's program holds more than {ushort.MaxValue} values, KIR1's most");

        public UiList<byte> Finish(string entry, IReadOnlyList<IrType> slots)
        {
            var name = Encoding.UTF8.GetBytes(entry);
            var bytes = new MemoryStream();
            // BinaryWriter writes little-endian, as KIR1 is.
            using (var w = new BinaryWriter(bytes))
            {
                w.Write("KIR1"u8);
                w.Write(checked((ushort)slots.Count));
                foreach (var slot in slots) w.Write((byte)slot);
                w.Write((ushort)Operand(_inputs.Count));
                w.Write((uint)_constants.Count);
                foreach (long constant in _constants) w.Write(constant);
                w.Write((ushort)1);
                w.Write(checked((byte)name.Length));
                w.Write(name);
                w.Write((uint)_instructions.Count);
                foreach (var (op, type, a, b, c) in _instructions)
                {
                    w.Write((byte)op);
                    w.Write((byte)type);
                    w.Write((ushort)a);
                    w.Write((ushort)b);
                    w.Write((ushort)c);
                }
            }
            return UiList.Create<byte>(bytes.ToArray());
        }
    }
}
