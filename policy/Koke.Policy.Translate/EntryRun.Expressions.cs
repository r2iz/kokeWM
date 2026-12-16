// SPDX-License-Identifier: MIT
using System;
using System.Linq;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.Operations;

namespace Koke.Policy.Translate
{
    sealed partial class EntryRun
    {
        Lane[] Eval(IOperation op)
        {
            _ct.ThrowIfCancellationRequested();
            Refusal.IfTooDeep(op);
            if (op.Type?.SpecialType == SpecialType.System_String || op is IInterpolatedStringOperation)
                throw new Refusal(Diags.Str, op, "a string");
            if (op.ConstantValue.HasValue)
            {
                switch (op.ConstantValue.Value)
                {
                    case double d: return new[] { Lane.Of(d) };
                    case int i: return new[] { Lane.Of(i) };
                    case bool b: return new[] { Lane.Of(b) };
                    default: throw new Refusal(Diags.Type, op, op.Type?.ToDisplayString() ?? "null");
                }
            }
            switch (op)
            {
                case ILocalReferenceOperation _:
                case IParameterReferenceOperation _:
                case IInlineArrayAccessOperation _:
                case IInstanceReferenceOperation _:
                    return Read(PlaceOf(op)!.Value, op);
                case IFieldReferenceOperation fr:
                {
                    if (PlaceOf(op) is { } place) return Read(place, op);
                    var whole = Eval(fr.Instance!);
                    var fields = Layouts.Of(fr.Instance!.Type!, op).Fields;
                    if (!fields.TryGetValue(fr.Field.Name, out var fo)) throw new Refusal(Diags.Type, op, $"the field {fr.Field.Name}");
                    return whole.Skip(fo.Off).Take(Layouts.Of(fo.Type, op).Size).ToArray();
                }
                case IPropertyReferenceOperation pr:
                    return Property(pr);
                case IConversionOperation cv:
                    return Convert(cv);
                case IBinaryOperation b:
                    return BinaryOperation(b);
                case IUnaryOperation u:
                {
                    if (u.IsChecked) throw new Refusal(Diags.Checked, op, FirstLine(op));
                    if (u.OperatorMethod != null) return Operator(u.OperatorMethod, new[] { Eval(u.Operand) }, op);
                    var x = Eval(u.Operand)[0];
                    switch (u.OperatorKind)
                    {
                        case UnaryOperatorKind.Plus: return new[] { x };
                        case UnaryOperatorKind.Minus: return new[] { Unary(Op.Neg, x, op) };
                        case UnaryOperatorKind.Not: return new[] { Unary(Op.Not, x, op) };
                        default: throw new Refusal(Diags.Unsupported, op, u.OperatorKind.ToString());
                    }
                }
                case IConditionalOperation c:
                {
                    if (c.IsRef) return Read(PlaceOf(op)!.Value, op);
                    var cond = Eval(c.Condition)[0];
                    if (cond.IsConst) return Eval(cond.Bits != 0 ? c.WhenTrue : c.WhenFalse!);
                    Lane[] t = Array.Empty<Lane>(), f = Array.Empty<Lane>();
                    Fork(cond, () => t = Eval(c.WhenTrue), () => f = Eval(c.WhenFalse!), op);
                    return t.Zip(f, (a, b) => Select(cond, a, b, op)).ToArray();
                }
                case ISimpleAssignmentOperation a:
                {
                    if (a.IsRef) throw new Refusal(Diags.RunTimeRef, op, "a ref reassigned");
                    var target = PlaceOf(a.Target) ?? throw new Refusal(Diags.Unsupported, a.Target, "the assignment's target");
                    var value = Eval(a.Value);
                    Write(target, value, op);
                    return value;
                }
                case ICompoundAssignmentOperation ca:
                {
                    if (ca.IsChecked) throw new Refusal(Diags.Checked, op, FirstLine(op));
                    if (!ca.InConversion.IsIdentity || !ca.OutConversion.IsIdentity)
                        throw new Refusal(Diags.Unsupported, op, $"a compound assignment that converts its {ca.Target.Type?.ToDisplayString()}");
                    var target = PlaceOf(ca.Target) ?? throw new Refusal(Diags.Unsupported, ca.Target, "the assignment's target");
                    var current = Read(target, op);
                    var rhs = Eval(ca.Value);
                    Lane[] value;
                    if (ca.OperatorMethod != null)
                    {
                        value = Operator(ca.OperatorMethod, new[] { current, rhs }, op);
                    }
                    else
                    {
                        var r = rhs[0];
                        if (current[0].T == Ty.F64 && r.T == Ty.I32) r = Unary(Op.I2F, r, op);
                        value = new[] { Binary(ca.OperatorKind, current[0], r, op) };
                    }
                    Write(target, value, op);
                    return value;
                }
                case IIncrementOrDecrementOperation inc:
                {
                    if (inc.IsChecked) throw new Refusal(Diags.Checked, op, FirstLine(op));
                    if (inc.OperatorMethod != null) throw new Refusal(Diags.NotBuiltIn, op, "a user ++ or --");
                    var target = PlaceOf(inc.Target) ?? throw new Refusal(Diags.Unsupported, inc.Target, "the increment's target");
                    var current = Read(target, op)[0];
                    var one = current.T == Ty.F64 ? Lane.Of(1.0) : Lane.Of(1);
                    var next = Arith(inc.Kind == OperationKind.Increment ? Op.Add : Op.Sub, current, one, op);
                    Write(target, new[] { next }, op);
                    return new[] { inc.IsPostfix ? current : next };
                }
                case IInvocationOperation inv:
                    return Invoke(inv);
                case IObjectCreationOperation oc:
                    return Create(oc);
                case IDefaultValueOperation dv:
                    return Zero(dv.Type!, op);
                case IArrayCreationOperation _:
                case ICollectionExpressionOperation _:
                case IArrayInitializerOperation _:
                    throw new Refusal(Diags.Alloc, op, FirstLine(op));
                case IAnonymousFunctionOperation _:
                case IDelegateCreationOperation _:
                case IMethodReferenceOperation _:
                    throw new Refusal(Diags.Lambda, op, op.Kind.ToString());
                case IThrowOperation _:
                    throw new Refusal(Diags.Exceptions, op, "throw");
                case ITupleOperation _:
                    throw new Refusal(Diags.Type, op, "a tuple");
                default:
                    throw new Refusal(Diags.Unsupported, op, op.Kind.ToString());
            }
        }

        Lane[] ToF64(Lane[] lanes, IOperation at) => lanes.Select(x => x.T == Ty.I32 ? Unary(Op.I2F, x, at) : x).ToArray();

        Lane[] BinaryOperation(IBinaryOperation b)
        {
            if (b.IsChecked) throw new Refusal(Diags.Checked, b, FirstLine(b));
            if (b.OperatorMethod != null) return Operator(b.OperatorMethod, new[] { Eval(b.LeftOperand), Eval(b.RightOperand) }, b);
            if (b.OperatorKind == BinaryOperatorKind.ConditionalAnd || b.OperatorKind == BinaryOperatorKind.ConditionalOr)
            {
                bool and = b.OperatorKind == BinaryOperatorKind.ConditionalAnd;
                if (SideEffects.FirstIn(b.RightOperand) is { } effect)
                    throw new Refusal(Diags.Unsupported, effect, $"a side effect on the right of {(and ? "&&" : "||")}, which runs only when the left is {(and ? "true" : "false")}");
                var left = Eval(b.LeftOperand)[0];
                if (left.IsConst) return left.Bits != 0 == and ? Eval(b.RightOperand) : new[] { left };
                return new[] { Logic(and ? Op.And : Op.Or, left, Eval(b.RightOperand)[0], b) };
            }
            return new[] { Binary(b.OperatorKind, Eval(b.LeftOperand)[0], Eval(b.RightOperand)[0], b) };
        }

        Lane Binary(BinaryOperatorKind kind, Lane a, Lane b, IOperation at)
        {
            if (a.T != b.T) throw new Refusal(Diags.Type, at, $"operands {a.T} and {b.T}");
            switch (kind)
            {
                case BinaryOperatorKind.Add: return Arith(Op.Add, a, b, at);
                case BinaryOperatorKind.Subtract: return Arith(Op.Sub, a, b, at);
                case BinaryOperatorKind.Multiply: return Arith(Op.Mul, a, b, at);
                case BinaryOperatorKind.Divide: return Arith(Op.Div, a, b, at);
                case BinaryOperatorKind.Remainder:
                    if (a.T != Ty.I32) throw new Refusal(Diags.Unsupported, at, "a remainder of doubles (SimulationMath.RemEuclid is one)");
                    return Arith(Op.Rem, a, b, at);
                case BinaryOperatorKind.Equals: return Compare(Op.Eq, a, b, at);
                case BinaryOperatorKind.NotEquals: return Compare(Op.Ne, a, b, at);
                case BinaryOperatorKind.LessThan: return Compare(Op.Lt, a, b, at);
                case BinaryOperatorKind.LessThanOrEqual: return Compare(Op.Le, a, b, at);
                case BinaryOperatorKind.GreaterThan: return Compare(Op.Lt, b, a, at);
                case BinaryOperatorKind.GreaterThanOrEqual: return Compare(Op.Le, b, a, at);
                case BinaryOperatorKind.And when a.T == Ty.Bool: return Logic(Op.And, a, b, at);
                case BinaryOperatorKind.Or when a.T == Ty.Bool: return Logic(Op.Or, a, b, at);
                case BinaryOperatorKind.ExclusiveOr when a.T == Ty.Bool: return Compare(Op.Ne, a, b, at);
                default: throw new Refusal(Diags.Unsupported, at, $"the operator {kind} on {a.T}");
            }
        }

        // add, sub, mul, div, rem of two f64 or two i32: folded here when both are constants
        // (exactly as KIR1 computes them), else written.
        Lane Arith(int op, Lane a, Lane b, IOperation? at)
        {
            if (a.T == Ty.Bool || a.T != b.T) throw new Refusal(Diags.Type, at, $"arithmetic on {a.T} and {b.T}");
            if (a.T == Ty.I32 && (op == Op.Div || op == Op.Rem))
            {
                if (!b.IsConst) throw new Refusal(Diags.Unsupported, at, "an integer division or remainder by a run-time value");
                if (b.Bits == 0 || b.Bits == -1) throw new Refusal(Diags.Unsupported, at, $"an integer division or remainder by {b.Bits} (write x / -1 as -x)");
            }
            if (a.IsConst && b.IsConst)
            {
                if (a.T == Ty.I32)
                {
                    int x = (int)a.Bits, y = (int)b.Bits;
                    switch (op)
                    {
                        case Op.Add: return Lane.Of(unchecked(x + y));
                        case Op.Sub: return Lane.Of(unchecked(x - y));
                        case Op.Mul: return Lane.Of(unchecked(x * y));
                        case Op.Div: return Lane.Of(x / y);
                        case Op.Rem: return Lane.Of(x % y);
                    }
                }
                else
                {
                    double x = Lane.Flush(a.F), y = Lane.Flush(b.F);
                    switch (op)
                    {
                        case Op.Add: return Lane.Of(x + y);
                        case Op.Sub: return Lane.Of(x - y);
                        case Op.Mul: return Lane.Of(x * y);
                        case Op.Div: return Lane.Of(x / y);
                    }
                }
            }
            return Lane.Raw(a.T, _raw.Emit(op, a.T, _raw.Of(a, at), _raw.Of(b, at), 0, at));
        }

        Lane Compare(int op, Lane a, Lane b, IOperation? at)
        {
            if (a.T != b.T || (a.T == Ty.Bool && op != Op.Eq && op != Op.Ne)) throw new Refusal(Diags.Type, at, $"a compare of {a.T} and {b.T}");
            if (a.IsConst && b.IsConst)
            {
                if (a.T == Ty.F64)
                {
                    double x = Lane.Flush(a.F), y = Lane.Flush(b.F);
                    return Lane.Of(op == Op.Lt ? x < y : op == Op.Le ? x <= y : op == Op.Eq ? x == y : x != y);
                }
                long p = a.Bits, q = b.Bits;
                return Lane.Of(op == Op.Lt ? p < q : op == Op.Le ? p <= q : op == Op.Eq ? p == q : p != q);
            }
            return Lane.Raw(Ty.Bool, _raw.Emit(op, Ty.Bool, _raw.Of(a, at), _raw.Of(b, at), 0, at));
        }

        Lane Logic(int op, Lane a, Lane b, IOperation? at)
        {
            if (a.T != Ty.Bool || b.T != Ty.Bool) throw new Refusal(Diags.Type, at, "logic on non-bools");
            bool and = op == Op.And;
            if (a.IsConst) return a.Bits != 0 == and ? b : a;
            if (b.IsConst) return b.Bits != 0 == and ? a : b;
            return Lane.Raw(Ty.Bool, _raw.Emit(op, Ty.Bool, _raw.Of(a, at), _raw.Of(b, at), 0, at));
        }

        Lane Unary(int op, Lane a, IOperation? at)
        {
            switch (op)
            {
                case Op.Not:
                    if (a.T != Ty.Bool) throw new Refusal(Diags.Type, at, "! of a non-bool");
                    if (a.IsConst) return Lane.Of(a.Bits == 0);
                    break;
                case Op.I2F:
                    if (a.T != Ty.I32) throw new Refusal(Diags.Type, at, "a conversion to double of a non-int");
                    if (a.IsConst) return Lane.Of((double)(int)a.Bits);
                    return Lane.Raw(Ty.F64, _raw.Emit(op, Ty.F64, _raw.Of(a, at), 0, 0, at));
                case Op.Neg:
                    if (a.T == Ty.Bool) throw new Refusal(Diags.Type, at, "- of a bool");
                    if (a.IsConst) return a.T == Ty.I32 ? Lane.Of(unchecked(-(int)a.Bits)) : Lane.Of(-Lane.Flush(a.F));
                    break;
                default:
                    if (a.T != Ty.F64) throw new Refusal(Diags.Type, at, "a function of a non-double");
                    break;
            }
            return Lane.Raw(a.T, _raw.Emit(op, a.T, _raw.Of(a, at), 0, 0, at));
        }

        /// <summary>A function of f64s: never folded here (the SDK folds the exact ones, kokeWM's libm computes the rest).</summary>
        Lane Function(int op, IOperation at, params Lane[] args)
        {
            foreach (var a in args)
            {
                if (a.T != Ty.F64) throw new Refusal(Diags.Type, at, "a function of a non-double");
            }
            int x = _raw.Of(args[0], at);
            int y = args.Length > 1 ? _raw.Of(args[1], at) : 0;
            int z = args.Length > 2 ? _raw.Of(args[2], at) : 0;
            return Lane.Raw(Ty.F64, _raw.Emit(op, Ty.F64, x, y, z, at));
        }

        Lane Select(Lane cond, Lane a, Lane b, IOperation? at)
        {
            if (cond.IsConst) return cond.Bits != 0 ? a : b;
            if (a.Same(b)) return a;
            if (a.T != b.T) throw new Refusal(Diags.Type, at, $"a choice between {a.T} and {b.T}");
            return Lane.Raw(a.T, _raw.Emit(Op.Select, a.T, _raw.Of(cond, at), _raw.Of(a, at), _raw.Of(b, at), at));
        }

        Lane[] Convert(IConversionOperation cv)
        {
            if (cv.IsChecked) throw new Refusal(Diags.Checked, cv, FirstLine(cv));
            if (cv.Type?.IsReferenceType == true && cv.Operand.Type?.IsValueType == true) throw new Refusal(Diags.Alloc, cv, "boxing");
            if (cv.OperatorMethod != null) throw new Refusal(Diags.Unsupported, cv, "a user-defined conversion");
            if (cv.Operand is IDefaultValueOperation) return Zero(cv.Type!, cv);
            var value = Eval(cv.Operand);
            if (cv.Conversion.IsIdentity || SymbolEqualityComparer.Default.Equals(cv.Operand.Type, cv.Type)) return value;
            var to = cv.Type?.SpecialType;
            var from = cv.Operand.Type?.SpecialType;
            if (cv.Conversion.IsNumeric && from == SpecialType.System_Int32 && to == SpecialType.System_Double)
                return new[] { Unary(Op.I2F, value[0], cv) };
            if (from == SpecialType.System_Double && to == SpecialType.System_Int32)
                throw new Refusal(Diags.Unsupported, cv, "a double converted to an int");
            throw new Refusal(Diags.Type, cv, $"a conversion of {cv.Operand.Type?.ToDisplayString()} to {cv.Type?.ToDisplayString()}");
        }

        Lane[] Create(IObjectCreationOperation oc)
        {
            var type = oc.Type!;
            if (oc.Initializer != null) throw new Refusal(Diags.Unsupported, oc, "an object initializer");
            if (type.TypeKind != TypeKind.Struct) throw new Refusal(Diags.Alloc, oc, type.ToDisplayString());
            var name = Known.NameOf(type);
            if (name == Layouts.Sdk + "Vec2" || name == Layouts.Sdk + "Edges")
            {
                if (oc.Arguments.Length == 0) return Zero(type, oc);
                // Run in the order written (Roslyn's Arguments are in evaluation order), laid out by parameter.
                var lanes = new Lane[oc.Arguments.Length][];
                foreach (var a in oc.Arguments) lanes[a.Parameter!.Ordinal] = ToF64(Eval(a.Value), oc);
                return lanes.SelectMany(x => x).ToArray();
            }
            if (oc.Constructor == null || oc.Constructor.IsImplicitlyDeclared)
            {
                Layouts.Of(type, oc);
                return Zero(type, oc);
            }
            throw new Refusal(Diags.Unsupported, oc, $"a constructor of {type.Name} (make it with default and set its fields)");
        }
    }
}
