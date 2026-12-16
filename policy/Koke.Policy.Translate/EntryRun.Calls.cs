// SPDX-License-Identifier: MIT
using System;
using System.Linq;
using System.Text;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.Operations;

namespace Koke.Policy.Translate
{
    sealed partial class EntryRun
    {
        /// <summary>The longest config path (the freeze table 1.7's key and path length).</summary>
        const int MaxConfigPath = 256;

        /// <summary>The highest place of a driven value (a mode has at most 8, an item 4; the SDK checks the mode's own count).</summary>
        const int MaxValuePlace = 7;

        Lane[] Invoke(IInvocationOperation inv)
        {
            var m = inv.TargetMethod;
            foreach (var a in inv.Arguments)
            {
                if (a.Value is IAnonymousFunctionOperation || a.Value is IDelegateCreationOperation || a.Value is IMethodReferenceOperation)
                    throw new Refusal(Diags.Lambda, a.Value, "a lambda argument");
            }
            if (m.MethodKind == MethodKind.LocalFunction) throw new Refusal(Diags.Lambda, inv, "a local function");
            if (inv.Instance != null && (inv.IsVirtual || m.IsVirtual || m.IsAbstract || m.IsOverride || m.ContainingType.TypeKind == TypeKind.Interface))
                throw new Refusal(Diags.Virtual, inv, m.Name);
            if (BuiltIn(inv) is { } lanes) return lanes;
            if (!Layouts.InSource(m)) throw new Refusal(Diags.NotBuiltIn, inv, $"{m.ContainingType.ToDisplayString()}.{m.Name}");
            if (m.IsGenericMethod) throw new Refusal(Diags.Type, inv, $"the generic method {m.Name}");
            Place? self = null;
            bool inSimulation = false;
            if (!m.IsStatic)
            {
                if (m.ContainingType.TypeKind == TypeKind.Struct)
                {
                    // C# runs a non-readonly method on a readonly place on a copy of it.
                    self = inv.Instance == null ? _f.This
                        : !m.IsReadOnly && ReadOnlyPlace(inv.Instance) ? Temporary(inv.Instance)
                        : PlaceOf(inv.Instance) ?? Temporary(inv.Instance);
                    if (self == null) throw new Refusal(Diags.Unsupported, inv, $"{m.Name} on no value");
                }
                else if (inv.Instance is IInstanceReferenceOperation && _f.InSimulation)
                {
                    inSimulation = true;
                }
                else
                {
                    throw new Refusal(Diags.Outside, inv, $"an instance method of {m.ContainingType.Name}");
                }
            }
            // Arguments run in the order they are written (Roslyn's Arguments are in evaluation order).
            var args = new (Place? Ref, Lane[]? Value)[m.Parameters.Length];
            foreach (var a in inv.Arguments) args[a.Parameter!.Ordinal] = Argument(a.Parameter!, a.Value);
            return Inline(m, self, inSimulation, args, inv);
        }

        /// <summary>A ref, in or out argument's place (an in argument that is no place: its value), or a value argument's value.</summary>
        (Place? Ref, Lane[]? Value) Argument(IParameterSymbol p, IOperation value)
        {
            if (p.RefKind != RefKind.None)
            {
                if (PlaceOf(value) is { } place) return (place, null);
                if (p.RefKind != RefKind.In) throw new Refusal(Diags.RunTimeRef, value, "a ref argument that is no place");
            }
            return (null, Eval(value));
        }

        /// <summary>Whether C# reads <paramref name="op"/> as a readonly place: an in parameter, a ref readonly local, a readonly field or a field of a readonly place, this in a readonly member.</summary>
        bool ReadOnlyPlace(IOperation op)
        {
            _ct.ThrowIfCancellationRequested();
            Refusal.IfTooDeep(op);
            switch (op)
            {
                case IParameterReferenceOperation p:
                    return p.Parameter.RefKind == RefKind.In || p.Parameter.RefKind == RefKind.RefReadOnlyParameter;
                case ILocalReferenceOperation l:
                    return l.Local.RefKind == RefKind.RefReadOnly;
                case IFieldReferenceOperation f:
                    return f.Field.IsReadOnly || (f.Instance != null && f.Instance.Type?.IsValueType == true && ReadOnlyPlace(f.Instance));
                case IInlineArrayAccessOperation ia:
                    return ReadOnlyPlace(ia.Instance);
                case IInstanceReferenceOperation _:
                    return _f.ReadOnlyThis;
                default:
                    return false;
            }
        }

        Place Temporary(IOperation value)
        {
            var lanes = Eval(value);
            var store = NewStore(lanes.Length, value);
            var place = new Place(store, 0, value.Type!);
            Write(place, lanes, value);
            return place;
        }

        /// <summary>An SDK operator by the fixed table, else the compilation's own operator inlined.</summary>
        Lane[] Operator(IMethodSymbol m, Lane[][] args, IOperation at)
        {
            if (Known.NameOf(m.ContainingType) == Layouts.Sdk + "Vec2")
            {
                Lane[] Each(int op, Lane[] a, Lane[] b) => a.Zip(b, (x, y) => Arith(op, x, y, at)).ToArray();
                Lane[] Splat(Lane[] s) => new[] { ToF64(s, at)[0], ToF64(s, at)[0] };
                var types = string.Join(",", m.Parameters.Select(p => p.Type.SpecialType == SpecialType.System_Double ? "d" : "v"));
                switch (m.Name + "(" + types + ")")
                {
                    case "op_Addition(v,v)": return Each(Op.Add, args[0], args[1]);
                    case "op_Subtraction(v,v)": return Each(Op.Sub, args[0], args[1]);
                    case "op_UnaryNegation(v)": return args[0].Select(x => Unary(Op.Neg, x, at)).ToArray();
                    case "op_Multiply(d,v)": return Each(Op.Mul, Splat(args[0]), args[1]);
                    case "op_Multiply(v,d)": return Each(Op.Mul, args[0], Splat(args[1]));
                    case "op_Division(v,d)": return Each(Op.Div, args[0], Splat(args[1]));
                }
            }
            if (Layouts.InSource(m)) return Inline(m, null, false, args.Select(a => ((Place?)null, (Lane[]?)a)).ToArray(), at);
            throw new Refusal(Diags.NotBuiltIn, at, $"{m.ContainingType.ToDisplayString()}.{m.Name}");
        }

        Lane[] Property(IPropertyReferenceOperation pr)
        {
            var owner = Known.NameOf(pr.Property.ContainingType);
            var name = (owner ?? pr.Property.ContainingType.ToDisplayString()) + "." + pr.Property.Name;
            switch (owner == null ? null : name)
            {
                case Layouts.Sdk + "Vec2.Zero":
                    return new[] { Lane.Of(0.0), Lane.Of(0.0) };
                case Layouts.Sdk + "Edges.Width":
                case Layouts.Sdk + "Edges.Height":
                case Layouts.Sdk + "Edges.TopLeft":
                {
                    var e = Eval(pr.Instance!);
                    if (pr.Property.Name == "Width") return new[] { Arith(Op.Sub, e[2], e[0], pr) };
                    if (pr.Property.Name == "Height") return new[] { Arith(Op.Sub, e[3], e[1], pr) };
                    return new[] { e[0], e[1] };
                }
            }
            if (Layouts.InSource(pr.Property)) throw new Refusal(Diags.Unsupported, pr, $"the property {pr.Property.Name} (make it a method)");
            throw new Refusal(Diags.NotBuiltIn, pr, name);
        }

        /// <summary>
        /// The built-in table (m7-plan 4.3, ADR-032 decision 14, J-5402): Math's functions of
        /// doubles that KIR1 has (Round's two midpoint rules kept apart; Clamp only with constant
        /// bounds in order, since C#'s throws otherwise), double.IsNaN, the SDK's RemEuclid, Hypot,
        /// Clamp and config values of the entry's input; each the referenced assemblies' type
        /// (<see cref="KnownTypes"/>), not a source's of the same name. Null: not a built-in.
        /// .NET's own hypot (double's, float's, any of System's) is refused (KOKE7018): its value
        /// depends on the .NET it runs on, so kokeWM's bits could not be promised to be C#'s.
        /// </summary>
        Lane[]? BuiltIn(IInvocationOperation inv)
        {
            var m = inv.TargetMethod;
            var ns = m.ContainingType.ContainingNamespace?.ToDisplayString() ?? "";
            if (m.Name == "Hypot" && !Layouts.InSource(m) && (ns == "System" || ns.StartsWith("System.", StringComparison.Ordinal)))
                throw new Refusal(Diags.DotNetHypot, inv,
                    $"{m.ContainingType.ToDisplayString()}.{m.Name} gives what the .NET it runs on gives, so kokeWM cannot promise its bits; write {Layouts.Sdk}SimulationMath.Hypot, koke-ir's algorithm, the same bits on both sides");
            if (!(Known.NameOf(m.ContainingType) is { } owner)) return null;
            var key = owner + "." + m.Name;
            var types = m.Parameters.Select(p => p.Type.SpecialType).ToArray();
            bool Of(params SpecialType[] want) => types.SequenceEqual(want);
            const SpecialType D = SpecialType.System_Double, I = SpecialType.System_Int32;
            // The numeric arguments, run in the order they are written, by their parameters' places.
            Lane[]? numbers = null;
            Lane[] Numbers()
            {
                if (numbers != null) return numbers;
                numbers = new Lane[m.Parameters.Length];
                foreach (var a in inv.Arguments)
                {
                    if (a.Parameter!.Type.SpecialType == D || a.Parameter.Type.SpecialType == I) numbers[a.Parameter.Ordinal] = Eval(a.Value)[0];
                }
                return numbers;
            }
            Lane Arg(int i) => ToF64(new[] { Numbers()[i] }, inv)[0];
            Lane IntArg(int i) => Numbers()[i];
            switch (key)
            {
                case "System.Math.Sqrt" when Of(D): return One(Function(Op.Sqrt, inv, Arg(0)));
                case "System.Math.Abs" when Of(D): return One(Function(Op.Abs, inv, Arg(0)));
                case "System.Math.Floor" when Of(D): return One(Function(Op.Floor, inv, Arg(0)));
                case "System.Math.Sin" when Of(D): return One(Function(Op.Sin, inv, Arg(0)));
                case "System.Math.Cos" when Of(D): return One(Function(Op.Cos, inv, Arg(0)));
                case "System.Math.Tan" when Of(D): return One(Function(Op.Tan, inv, Arg(0)));
                case "System.Math.Exp" when Of(D): return One(Function(Op.Exp, inv, Arg(0)));
                case "System.Math.Atan2" when Of(D, D): return One(Function(Op.Atan2, inv, Arg(0), Arg(1)));
                case "System.Math.Min" when Of(D, D): return One(Function(Op.Min, inv, Arg(0), Arg(1)));
                case "System.Math.Max" when Of(D, D): return One(Function(Op.Max, inv, Arg(0), Arg(1)));
                case "System.Math.Min" when Of(I, I):
                {
                    var a = IntArg(0);
                    var b = IntArg(1);
                    return One(Select(Compare(Op.Lt, b, a, inv), b, a, inv));
                }
                case "System.Math.Max" when Of(I, I):
                {
                    var a = IntArg(0);
                    var b = IntArg(1);
                    return One(Select(Compare(Op.Lt, a, b, inv), b, a, inv));
                }
                case "System.Math.Clamp" when Of(D, D, D):
                {
                    var (x, low, high) = (Arg(0), Arg(1), Arg(2));
                    // C# compares the bounds unflushed: where both lanes are flushed to ±0, the
                    // order is known only from C#'s own constants (a subnormal bound's sign).
                    double? Written(int ordinal) =>
                        inv.Arguments.Single(a => a.Parameter!.Ordinal == ordinal).Value.ConstantValue is { HasValue: true, Value: double d } ? d : (double?)null;
                    bool hidden = low.IsConst && high.IsConst && low.F == 0 && high.F == 0
                        && !(Written(1) is double l && Written(2) is double h && !(l > h));
                    if (!low.IsConst || !high.IsConst || low.F > high.F || hidden)
                        throw new Refusal(Diags.Exceptions, inv,
                            $"Math.Clamp throws when its low bound is above its high one, which bounds known only at run time could be; write {Layouts.Sdk}SimulationMath.Clamp, which never throws");
                    return One(Function(Op.Clamp, inv, x, low, high));
                }
                case "System.Math.Round" when Of(D): return One(Function(Op.RoundEven, inv, Arg(0)));
                case "System.Math.Round" when types.Length == 2 && types[0] == D && Known.NameOf(m.Parameters[1].Type) == "System.MidpointRounding":
                {
                    var mode = inv.Arguments.Single(a => a.Parameter!.Ordinal == 1).Value.ConstantValue;
                    if (mode.HasValue && mode.Value is int rule && (rule == 0 || rule == 1))
                        return One(Function(rule == 1 ? Op.RoundAway : Op.RoundEven, inv, Arg(0)));
                    throw new Refusal(Diags.NotBuiltIn, inv, "Math.Round with a rule other than ToEven and AwayFromZero");
                }
                case "double.IsNaN" when Of(D):
                {
                    var x = Arg(0);
                    return One(Compare(Op.Ne, x, x, inv));
                }
                case Layouts.Sdk + "SimulationMath.RemEuclid" when Of(D, D): return One(Function(Op.RemEuclid, inv, Arg(0), Arg(1)));
                case Layouts.Sdk + "SimulationMath.Hypot" when Of(D, D): return One(Function(Op.Hypot, inv, Arg(0), Arg(1)));
                case Layouts.Sdk + "SimulationMath.Clamp" when Of(D, D, D): return One(Function(Op.Clamp, inv, Arg(0), Arg(1), Arg(2)));
                case Layouts.Sdk + "SimulationInput.Config":
                {
                    if (!(inv.Instance != null && PlaceOf(inv.Instance) is { } input && input.S == _input && input.Off == 0))
                        throw new Refusal(Diags.Unsupported, inv, "Config on another SimulationInput than the entry's own input (kokeWM gives its values to that one alone)");
                    var path = inv.Arguments[0].Value.ConstantValue;
                    if (!path.HasValue || !(path.Value is string text) || text.Length == 0 || Encoding.UTF8.GetByteCount(text) > MaxConfigPath)
                        throw new Refusal(Diags.Str, inv.Arguments[0].Value, $"a config path is a string constant of 1 to {MaxConfigPath} bytes");
                    return One(Lane.Raw(Ty.F64, _raw.Emit(Op.Input, Ty.F64, _sim.ConfigInput(text), 0, 0, inv)));
                }
                case Layouts.Overview + "OverviewFrameInput.Config":
                case Layouts.Overview + "OverviewFrameInput.ModeValue":
                case Layouts.Overview + "OverviewFrameInput.ItemValue":
                {
                    if (!(inv.Instance != null && PlaceOf(inv.Instance) is { } input && input.S == _input && input.Off == 0))
                        throw new Refusal(Diags.Unsupported, inv, $"{m.Name} on another OverviewFrameInput than the frame's own input (kokeWM gives its values to that one alone)");
                    var argument = inv.Arguments[0].Value.ConstantValue;
                    if (m.Name == "Config")
                    {
                        if (!argument.HasValue || !(argument.Value is string text) || text.Length == 0 || Encoding.UTF8.GetByteCount(text) > MaxConfigPath)
                            throw new Refusal(Diags.Str, inv.Arguments[0].Value, $"a config path is a string constant of 1 to {MaxConfigPath} bytes");
                        return One(Lane.Raw(Ty.F64, _raw.Emit(Op.Input, Ty.F64, _sim.ConfigInput(text), 0, 0, inv)));
                    }
                    if (!argument.HasValue || !(argument.Value is int place) || place < 0 || place > MaxValuePlace)
                        throw new Refusal(Diags.Unsupported, inv.Arguments[0].Value, $"a driven value's place is an int constant of 0 to {MaxValuePlace}");
                    return One(Lane.Raw(Ty.F64, _raw.Emit(Op.Input, Ty.F64, _sim.ValueInput(m.Name == "ItemValue", place), 0, 0, inv)));
                }
            }
            return null;
        }

        static Lane[] One(Lane lane) => new[] { lane };

        /// <summary>
        /// Inlines a method of the compilation: ref, in and out parameters alias the caller's
        /// places, value parameters are copies. Its returned lanes (none for void).
        /// </summary>
        Lane[] Inline(IMethodSymbol m, Place? self, bool inSimulation, (Place? Ref, Lane[]? Value)[] args, IOperation at)
        {
            if (_inlining.Any(x => SymbolEqualityComparer.Default.Equals(x, m.OriginalDefinition)))
                throw new Refusal(Diags.Recursion, at, m.Name);
            if (_inlining.Count >= Budget.InlineDepth) throw new Refusal(Diags.TooLarge, at, $"inlined more than {Budget.InlineDepth} deep");
            Refusal.IfInitialized(m.ContainingType, at);
            _budget.InlineCall(at);
            var frame = new Frame { This = self, ReadOnlyThis = self != null && m.IsReadOnly, InSimulation = inSimulation };
            for (int i = 0; i < m.Parameters.Length; i++)
            {
                var p = m.Parameters[i];
                var (place, lanes) = args[i];
                if (place != null)
                {
                    frame.Params[p] = place.Value;
                    continue;
                }
                var store = NewStore(Layouts.Of(p.Type, at).Size, at);
                var pl = new Place(store, 0, p.Type);
                Write(pl, lanes!, at);
                frame.Params[p] = pl;
            }
            var caller = _f;
            _f = frame;
            _inlining.Add(m.OriginalDefinition);
            try
            {
                ExecBody(m, at);
            }
            finally
            {
                _inlining.RemoveAt(_inlining.Count - 1);
                _f = caller;
            }
            if (m.ReturnsVoid) return Array.Empty<Lane>();
            if (m.ReturnsByRef || m.ReturnsByRefReadonly) throw new Refusal(Diags.RunTimeRef, at, "a ref return");
            var returned = frame.Return ?? throw new Refusal(Diags.Return, at, $"{m.Name} returns no value as its last statement");
            var want = Layouts.Of(m.ReturnType, at).Lanes;
            return returned.Select((l, i) => want[i] == Ty.F64 && l.T == Ty.I32 ? Unary(Op.I2F, l, at) : l).ToArray();
        }
    }

    /// <summary>What may change a place: an assignment, an increment, or a call that may write through a ref or its own struct.</summary>
    static class SideEffects
    {
        public static IOperation? FirstIn(IOperation op)
        {
            foreach (var d in op.DescendantsAndSelf())
            {
                switch (d)
                {
                    case IAssignmentOperation _:
                    case IIncrementOrDecrementOperation _:
                        return d;
                    case IInvocationOperation inv:
                        var m = inv.TargetMethod;
                        if (m.Parameters.Any(p => p.RefKind == RefKind.Ref || p.RefKind == RefKind.Out)) return d;
                        if (!m.IsStatic && m.ContainingType.TypeKind == TypeKind.Struct && !m.IsReadOnly) return d;
                        break;
                }
            }
            return null;
        }
    }
}
