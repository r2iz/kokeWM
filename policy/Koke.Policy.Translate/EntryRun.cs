// SPDX-License-Identifier: MIT
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.Operations;

namespace Koke.Policy.Translate
{
    /// <summary>The lanes of one value the run holds: a local, a parameter, the state, a temporary.</summary>
    sealed class LaneStore
    {
        public LaneStore(int size, int born)
        {
            L = new Lane[size];
            Born = born;
        }

        public Lane[] L { get; }

        /// <summary>How many run-time branches were open when it was made: a branch saves only what is older.</summary>
        public int Born { get; }
    }

    /// <summary>Where a value of a type is: a store and the offset of its first lane.</summary>
    readonly struct Place
    {
        public Place(LaneStore store, int off, ITypeSymbol type)
        {
            S = store;
            Off = off;
            Type = type;
        }

        public LaneStore S { get; }

        public int Off { get; }

        public ITypeSymbol Type { get; }
    }

    /// <summary>
    /// One entry of a simulation run symbolically (m7-plan 4.3, P0-1): its statements executed
    /// over lanes that are constants or raw instructions, constant <c>for</c> loops unrolled, a
    /// run-time <c>if</c> or <c>?:</c> run on both arms and joined lane by lane with selects, the
    /// compilation's own static and struct methods inlined, the built-ins by their table
    /// (the built-in table of <c>BuiltIn</c>). A local lives in its block only; a branch saves the lanes it
    /// writes the first time it writes them (copy on write), so that its cost is what it writes,
    /// not what is live. Everything is bounded by the entry's <see cref="Budget"/>.
    /// </summary>
    sealed partial class EntryRun
    {
        sealed class Frame
        {
            public readonly Dictionary<ISymbol, Place> Locals = new Dictionary<ISymbol, Place>(SymbolEqualityComparer.Default);
            public readonly Dictionary<ISymbol, Place> Params = new Dictionary<ISymbol, Place>(SymbolEqualityComparer.Default);
            public Place? This;
            public bool ReadOnlyThis;
            public bool InSimulation;
            public Lane[]? Return;
        }

        // The lanes a run-time branch wrote, with what they held before, in the order first written.
        sealed class Journal
        {
            public readonly Dictionary<(LaneStore, int), Lane> Saved = new Dictionary<(LaneStore, int), Lane>();
            public readonly List<(LaneStore Store, int Lane)> Order = new List<(LaneStore, int)>();
        }

        readonly SimulationTranslation _sim;
        readonly CancellationToken _ct;
        readonly Budget _budget = new Budget();
        readonly RawCode _raw;
        readonly List<IMethodSymbol> _inlining = new List<IMethodSymbol>();
        readonly List<Journal> _journals = new List<Journal>();
        Frame _f = new Frame();
        // The entry's input, the one place Config reads kokeWM's values for.
        LaneStore? _input;

        // How many run-time branches were open when the statement that runs began: an out
        // variable declared inside a ?: of it lives in that statement's block, not in the ?:'s arm.
        int _statementDepth;

        public EntryRun(SimulationTranslation simulation, CancellationToken ct)
        {
            _sim = simulation;
            _ct = ct;
            _raw = new RawCode(simulation.Compile);
        }

        public RawCode Raw => _raw;

        public Budget Budget => _budget;

        Layouts Layouts => _sim.Layouts;

        KnownTypes Known => _sim.Known;

        /// <summary>
        /// Runs <paramref name="method"/> (null: an entry the simulation leaves to the base, which
        /// does nothing) on the state's lanes as loaded and the input's, and writes a store for
        /// every slot whose lane changed.
        /// </summary>
        public void Run(IMethodSymbol? method)
        {
            var state = _sim.State;
            var stateStore = NewStore(state.Size, null);
            var slotOf = _sim.SlotOf;
            for (int i = 0; i < state.Size; i++)
            {
                // A frame program's outputs start at 0 and are never loaded (koke-ir's EverySlot).
                if (_sim.Overview)
                {
                    stateStore.L[i] = Lane.Of(0.0);
                    continue;
                }
                var lane = state.Lanes[i];
                int load = _raw.Emit(Op.Load, lane == Ty.F64 ? Ty.F64 : Ty.I32, slotOf[i], 0, 0, null);
                stateStore.L[i] = lane == Ty.Bool
                    ? Lane.Raw(Ty.Bool, _raw.Emit(Op.Ne, Ty.Bool, load, _raw.Of(Lane.Of(0), null), 0, null))
                    : Lane.Raw(lane, load);
            }
            var initial = (Lane[])stateStore.L.Clone();
            var inputStore = NewStore(_sim.Input.Size, null);
            for (int i = 0; i < _sim.Input.Size; i++)
                inputStore.L[i] = Lane.Raw(Ty.F64, _raw.Emit(Op.Input, Ty.F64, i, 0, 0, null));
            _input = inputStore;
            if (method != null)
            {
                _f.InSimulation = true;
                _f.Params[method.Parameters[0]] = new Place(stateStore, 0, method.Parameters[0].Type);
                _f.Params[method.Parameters[1]] = new Place(inputStore, 0, method.Parameters[1].Type);
                _inlining.Add(method.OriginalDefinition);
                ExecBody(method, null);
            }
            for (int i = 0; i < state.Size; i++)
            {
                var lane = stateStore.L[i];
                if (lane.Same(initial[i]) && !_sim.Overview) continue;
                var value = state.Lanes[i] == Ty.Bool ? Select(lane, Lane.Of(1), Lane.Of(0), null) : lane;
                _raw.Emit(Op.Store, value.T, slotOf[i], _raw.Of(value, null), 0, null);
            }
        }

        // ---- stores, places, the branches' journals ----

        LaneStore NewStore(int size, IOperation? at, int? born = null)
        {
            _budget.Made(size, at);
            return new LaneStore(size, born ?? _journals.Count);
        }

        Lane[] Read(Place p, IOperation at)
        {
            int n = Layouts.Of(p.Type, at).Size;
            var lanes = new Lane[n];
            Array.Copy(p.S.L, p.Off, lanes, 0, n);
            return lanes;
        }

        void Write(Place p, Lane[] value, IOperation? at)
        {
            var lanes = Layouts.Of(p.Type, at).Lanes;
            if (lanes.Length != value.Length) throw new Refusal(Diags.Type, at, $"{value.Length} values written to a {p.Type.ToDisplayString()}");
            for (int i = 0; i < value.Length; i++)
            {
                var lane = value[i];
                if (lanes[i] == Ty.F64 && lane.T == Ty.I32) lane = Unary(Op.I2F, lane, at);
                if (lane.T != lanes[i]) throw new Refusal(Diags.Type, at, $"a {lane.T} written to a {lanes[i]}");
                WriteLane(p.S, p.Off + i, lane, at);
            }
        }

        void WriteLane(LaneStore store, int lane, Lane value, IOperation? at)
        {
            if (_journals.Count > store.Born)
            {
                var journal = _journals[_journals.Count - 1];
                var key = (store, lane);
                if (!journal.Saved.ContainsKey(key))
                {
                    _budget.Snapshot(1, at);
                    journal.Saved[key] = store.L[lane];
                    journal.Order.Add(key);
                }
            }
            store.L[lane] = value;
        }

        /// <summary>
        /// Runs both arms of a run-time branch from the same lanes and joins every lane either one
        /// wrote by <c>select(cond, after true, after false)</c>.
        /// </summary>
        void Fork(Lane cond, Action whenTrue, Action? whenFalse, IOperation at)
        {
            var first = Arm(whenTrue);
            var second = Arm(whenFalse);
            _budget.Snapshot(first.Order.Count + second.Order.Count, at);
            // Every lane is as it was before the branch now, so that an enclosing branch's journal
            // saves that value when the joins write. The joins go in the order the arms first wrote.
            foreach (var key in first.Order.Concat(second.Order.Where(k => !first.Saved.ContainsKey(k))))
            {
                var (store, lane) = key;
                var before = store.L[lane];
                var t = first.Saved.TryGetValue(key, out var written) ? written : before;
                var f = second.Saved.TryGetValue(key, out written) ? written : before;
                WriteLane(store, lane, Select(cond, t, f, at), at);
            }
        }

        // Runs one arm of a branch and puts back every lane it wrote: the journal it gives holds what
        // each lane held after the arm (not before).
        Journal Arm(Action? arm)
        {
            var journal = new Journal();
            _journals.Add(journal);
            arm?.Invoke();
            _journals.RemoveAt(_journals.Count - 1);
            var after = new Journal();
            foreach (var key in journal.Order)
            {
                var (store, lane) = key;
                after.Saved[key] = store.L[lane];
                after.Order.Add(key);
                store.L[lane] = journal.Saved[key];
            }
            return after;
        }

        // ---- statements ----

        void ExecBody(IMethodSymbol method, IOperation? call)
        {
            var body = _sim.BodyOf(method, _ct) ?? throw new Refusal(Diags.Unsupported, call, $"{method.Name} has no body the translator can read");
            var statements = body is IBlockOperation block ? block.Operations : ImmutableOne(body);
            for (int i = 0; i < statements.Length; i++)
            {
                if (statements[i] is IReturnOperation ret)
                {
                    if (i != statements.Length - 1) throw new Refusal(Diags.Return, ret, "a statement follows it");
                    if (ret.ReturnedValue != null) _f.Return = Eval(ret.ReturnedValue);
                    continue;
                }
                Exec(statements[i]);
            }
            if (body is IBlockOperation scope) EndScope(scope.Locals);
        }

        static System.Collections.Immutable.ImmutableArray<IOperation> ImmutableOne(IOperation op) =>
            System.Collections.Immutable.ImmutableArray.Create(op);

        void EndScope(System.Collections.Immutable.ImmutableArray<ILocalSymbol> locals)
        {
            foreach (var local in locals) _f.Locals.Remove(local);
        }

        void Exec(IOperation op)
        {
            int enclosing = _statementDepth;
            _statementDepth = _journals.Count;
            try
            {
                ExecStatement(op);
            }
            finally
            {
                _statementDepth = enclosing;
            }
        }

        void ExecStatement(IOperation op)
        {
            _ct.ThrowIfCancellationRequested();
            Refusal.IfTooDeep(op);
            switch (op)
            {
                case IBlockOperation b:
                    foreach (var s in b.Operations) Exec(s);
                    EndScope(b.Locals);
                    break;
                case IVariableDeclarationGroupOperation g:
                    foreach (var d in g.Declarations)
                        foreach (var v in d.Declarators) Declare(v, d);
                    break;
                case IExpressionStatementOperation e:
                    Eval(e.Operation);
                    break;
                case IConditionalOperation c:
                {
                    var cond = Eval(c.Condition)[0];
                    if (cond.IsConst)
                    {
                        if (cond.Bits != 0) Exec(c.WhenTrue);
                        else if (c.WhenFalse != null) Exec(c.WhenFalse);
                    }
                    else
                    {
                        Fork(cond, () => Exec(c.WhenTrue), c.WhenFalse == null ? null : (Action)(() => Exec(c.WhenFalse)), c);
                    }
                    break;
                }
                case IForLoopOperation f:
                    ExecFor(f);
                    break;
                case IWhileLoopOperation _:
                case IForEachLoopOperation _:
                    throw new Refusal(Diags.Loop, op, FirstLine(op));
                case IReturnOperation _:
                    throw new Refusal(Diags.Return, op, "inside a block, a branch or a loop");
                case ITryOperation _:
                case IThrowOperation _:
                    throw new Refusal(Diags.Exceptions, op, FirstLine(op));
                case ILocalFunctionOperation _:
                    throw new Refusal(Diags.Lambda, op, "a local function");
                case IBranchOperation br:
                    throw new Refusal(Diags.Unsupported, op, br.BranchKind == BranchKind.Break ? "break" : br.BranchKind == BranchKind.Continue ? "continue" : "goto");
                case ISwitchOperation _:
                    throw new Refusal(Diags.Unsupported, op, "switch");
                case IEmptyOperation _:
                    break;
                default:
                    throw new Refusal(Diags.Unsupported, op, FirstLine(op));
            }
        }

        static string FirstLine(IOperation op) => op.Syntax.ToString().Split('\n')[0].Trim();

        void Declare(IVariableDeclaratorOperation v, IVariableDeclarationOperation d)
        {
            var init = v.Initializer?.Value ?? d.Initializer?.Value;
            if (v.Symbol.RefKind != RefKind.None)
            {
                var place = init == null ? null : PlaceOf(init);
                if (place == null) throw new Refusal(Diags.RunTimeRef, init ?? (IOperation)v, "a ref local");
                _f.Locals[v.Symbol] = place.Value;
                return;
            }
            var lanes = init != null ? Eval(init) : Zero(v.Symbol.Type, v);
            var store = NewStore(Layouts.Of(v.Symbol.Type, v).Size, v);
            var p = new Place(store, 0, v.Symbol.Type);
            Write(p, lanes, v);
            _f.Locals[v.Symbol] = p;
        }

        void ExecFor(IForLoopOperation f)
        {
            foreach (var b in f.Before) Exec(b);
            int n = 0;
            while (true)
            {
                if (f.Condition == null) throw new Refusal(Diags.LoopBound, f, "no condition");
                var c = Eval(f.Condition)[0];
                if (!c.IsConst) throw new Refusal(Diags.LoopBound, f.Condition, f.Condition.Syntax.ToString());
                if (c.Bits == 0) break;
                if (++n > Budget.LoopIterations) throw new Refusal(Diags.TooLarge, f, $"more than {Budget.LoopIterations} iterations of one loop");
                _budget.Iteration(f);
                Exec(f.Body);
                foreach (var a in f.AtLoopBottom) Exec(a);
            }
            EndScope(f.Locals);
        }

        // ---- places ----

        Place? PlaceOf(IOperation op)
        {
            _ct.ThrowIfCancellationRequested();
            Refusal.IfTooDeep(op);
            switch (op)
            {
                case ILocalReferenceOperation l:
                    return _f.Locals.TryGetValue(l.Local, out var lp) ? lp : throw new Refusal(Diags.Unsupported, op, $"the local {l.Local.Name} out of its scope");
                case IParameterReferenceOperation p:
                    return _f.Params.TryGetValue(p.Parameter, out var pp) ? pp : throw new Refusal(Diags.Unsupported, op, $"the parameter {p.Parameter.Name}");
                case IInstanceReferenceOperation _:
                    if (_f.This is { } self) return self;
                    throw new Refusal(Diags.Outside, op, "the simulation object's own state");
                case IFieldReferenceOperation fr when !fr.Field.IsConst:
                {
                    if (fr.Field.IsStatic) throw new Refusal(Diags.Outside, op, $"the static field {fr.Field.Name}");
                    if (fr.Instance is IInstanceReferenceOperation && _f.This == null)
                        throw new Refusal(Diags.Outside, op, $"the simulation's own field {fr.Field.Name}");
                    var inst = PlaceOf(fr.Instance!);
                    if (inst == null) return null;
                    var fields = Layouts.Of(inst.Value.Type, op).Fields;
                    if (!fields.TryGetValue(fr.Field.Name, out var fo)) throw new Refusal(Diags.Type, op, $"the field {fr.Field.Name}");
                    return new Place(inst.Value.S, inst.Value.Off + fo.Off, fo.Type);
                }
                case IInlineArrayAccessOperation ia:
                {
                    var array = PlaceOf(ia.Instance);
                    if (array == null) return null;
                    var layout = Layouts.Of(array.Value.Type, op);
                    var index = Eval(ia.Argument)[0];
                    if (!index.IsConst || index.T != Ty.I32) throw new Refusal(Diags.DynamicIndex, ia.Argument, ia.Argument.Syntax.ToString());
                    if (index.Bits < 0 || index.Bits >= layout.Length) throw new Refusal(Diags.Index, ia.Argument, $"{index.Bits} of {layout.Length}");
                    return new Place(array.Value.S, array.Value.Off + (int)index.Bits * Layouts.Of(layout.Element!, op).Size, layout.Element!);
                }
                case IConditionalOperation c when c.IsRef:
                {
                    var cond = Eval(c.Condition)[0];
                    if (!cond.IsConst) throw new Refusal(Diags.RunTimeRef, op, FirstLine(op));
                    return PlaceOf(cond.Bits != 0 ? c.WhenTrue : c.WhenFalse!);
                }
                case IDeclarationExpressionOperation d when d.Expression is ILocalReferenceOperation declared:
                {
                    // `out double x`: a local of the enclosing statement's block, made where it is
                    // declared (even inside a ?: arm) and zero from then, so that the branches of
                    // its block save and join it.
                    var store = NewStore(Layouts.Of(declared.Local.Type, op).Size, op, _statementDepth);
                    var zero = Zero(declared.Local.Type, op);
                    Array.Copy(zero, store.L, zero.Length);
                    var place = new Place(store, 0, declared.Local.Type);
                    _f.Locals[declared.Local] = place;
                    return place;
                }
                case IArrayElementReferenceOperation _:
                    throw new Refusal(Diags.Alloc, op, "an array");
                default:
                    return null;
            }
        }

        Lane[] Zero(ITypeSymbol type, IOperation at) =>
            Layouts.Of(type, at).Lanes.Select(t => t == Ty.F64 ? Lane.Of(0.0) : Lane.K(t, 0)).ToArray();
    }
}
