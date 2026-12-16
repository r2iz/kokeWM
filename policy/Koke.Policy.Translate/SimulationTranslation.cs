// SPDX-License-Identifier: MIT
using System.Collections.Generic;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.Operations;

namespace Koke.Policy.Translate
{
    /// <summary>What translating one simulation gave: its generated source, or its refusals.</summary>
    sealed class TranslationResult
    {
        public string HintName { get; set; } = "";

        public string? Source { get; set; }

        public List<Diagnostic> Diagnostics { get; } = new List<Diagnostic>();
    }

    /// <summary>
    /// One <c>WindowSimulation&lt;TState&gt;</c> of the compilation translated (m7-plan 4.3): its
    /// state's slots (f64 lanes first, then i32 ones, a bool held as an i32), each entry it has run
    /// symbolically (<see cref="EntryRun"/>), and the generated code whose module initializer hands
    /// the SDK the raw instructions as one string literal. An overview frame program
    /// (<c>OverviewFrame&lt;TOutputs&gt;</c>; m7-plan 4.6) is translated the same way: its one entry,
    /// <c>frame</c>, over its outputs (every lane an f64, starting at 0 and every one stored), its
    /// input the contract's OverviewSymbols, then its config values and driven values.
    /// </summary>
    sealed class SimulationTranslation
    {
        /// <summary>The entries the contract has (freeze table 1.3): the first four always, the others when overridden.</summary>
        static readonly (string Method, string Entry, bool Required)[] Entries =
        {
            ("Init", "init", true), ("Step", "step", true), ("Grab", "grab", true), ("Release", "release", true),
            ("Drag", "drag", false), ("Resize", "resize", false), ("Scale", "scale", false), ("Jump", "jump", false),
        };

        /// <summary>The overview frame program's one entry.</summary>
        static readonly (string Method, string Entry, bool Required)[] FrameEntry = { ("Frame", "frame", true) };

        /// <summary>The most slots of a state (the freeze table 1.7; the SDK's SimulationPrograms.MaxSlots), and of a frame program's outputs (OverviewPrograms.MaxOutputs).</summary>
        const int MaxSlots = 1024;

        readonly Compilation _compilation;
        readonly Dictionary<IMethodSymbol, IOperation?> _bodies = new Dictionary<IMethodSymbol, IOperation?>(SymbolEqualityComparer.Default);
        readonly Dictionary<SyntaxTree, SemanticModel> _models = new Dictionary<SyntaxTree, SemanticModel>();
        // The inputs past the symbols: a config path (kind 0), a mode value (1) or an item value (2) by its place.
        readonly List<(byte Kind, string Path, int Place)> _extras = new List<(byte, string, int)>();

        SimulationTranslation(Compilation compilation, KnownTypes known, CompileBudget compile, bool overview, CancellationToken ct)
        {
            _compilation = compilation;
            Known = known;
            Compile = compile;
            Overview = overview;
            Layouts = new Layouts(compilation, known, ct);
        }

        /// <summary>Whether it is an overview frame program (else a simulation).</summary>
        public bool Overview { get; }

        /// <summary>How many of the input's lanes are the contract's symbols: 12 SimulationSymbols, 16 OverviewSymbols.</summary>
        int Symbols => Overview ? 16 : 12;

        public Layouts Layouts { get; }

        /// <summary>The referenced assemblies' types the translator knows.</summary>
        public KnownTypes Known { get; }

        /// <summary>The budget the compile's simulations share.</summary>
        public CompileBudget Compile { get; }

        public Layout State { get; private set; } = null!;

        /// <summary>Each state lane's name (<see cref="Layouts.NamesOf"/>).</summary>
        public string[] StateNames { get; private set; } = System.Array.Empty<string>();

        public Layout Input { get; private set; } = null!;

        /// <summary>Each state lane's slot.</summary>
        public int[] SlotOf { get; private set; } = System.Array.Empty<int>();

        /// <summary>The input index of a config path (inputs past the symbols), shared by the entries.</summary>
        public int ConfigInput(string path) => ExtraInput((0, path, 0));

        /// <summary>The input index of an overview frame's driven value: the mode's (<paramref name="item"/> false) or the item's, by its place.</summary>
        public int ValueInput(bool item, int place) => ExtraInput((item ? (byte)2 : (byte)1, "", place));

        int ExtraInput((byte Kind, string Path, int Place) extra)
        {
            int at = _extras.IndexOf(extra);
            if (at < 0)
            {
                at = _extras.Count;
                _extras.Add(extra);
            }
            return Symbols + at;
        }

        public IOperation? BodyOf(IMethodSymbol method, CancellationToken ct)
        {
            var key = method.OriginalDefinition;
            if (_bodies.TryGetValue(key, out var known)) return known;
            IOperation? body = null;
            if (key.DeclaringSyntaxReferences.Length == 1)
            {
                var syntax = key.DeclaringSyntaxReferences[0].GetSyntax(ct);
                if (Deeper(syntax, MaxSyntaxDepth, ct))
                    throw new Refusal(Diags.TooLarge, null, $"{method.Name} nests its syntax more than {MaxSyntaxDepth} levels deep");
                if (!_models.TryGetValue(syntax.SyntaxTree, out var model))
                {
                    model = _compilation.GetSemanticModel(syntax.SyntaxTree);
                    _models[syntax.SyntaxTree] = model;
                }
                switch (model.GetOperation(syntax, ct))
                {
                    case IMethodBodyOperation m:
                        body = (IOperation?)m.BlockBody ?? m.ExpressionBody;
                        break;
                    case IConstructorBodyOperation _:
                        body = null;
                        break;
                }
            }
            _bodies[key] = body;
            return body;
        }

        /// <summary>
        /// The deepest a method's syntax may nest (its statements and expressions together): Roslyn's
        /// operation tree of a method is built recursively (<c>GetOperation</c>), and ifs nested
        /// 3,000 deep overflow the compiler thread's stack there (O1, J-6624), so a body nested past
        /// this is refused before it is asked for. Ordinary code nests a few dozen levels.
        /// </summary>
        const int MaxSyntaxDepth = 1000;

        // Whether `root` nests past `limit` levels, walked without recursion.
        static bool Deeper(SyntaxNode root, int limit, CancellationToken ct)
        {
            var pending = new Stack<(SyntaxNode Node, int Depth)>();
            pending.Push((root, 0));
            while (pending.Count > 0)
            {
                ct.ThrowIfCancellationRequested();
                var (node, depth) = pending.Pop();
                if (depth > limit) return true;
                foreach (var child in node.ChildNodes()) pending.Push((child, depth + 1));
            }
            return false;
        }

        /// <summary>Translates <paramref name="type"/>, a simulation (<see cref="KnownTypes.StateOf"/> is not null) or an overview frame program (<see cref="KnownTypes.OutputsOf"/> is not null).</summary>
        public static TranslationResult Run(Compilation compilation, KnownTypes known, INamedTypeSymbol type, CompileBudget compile, CancellationToken ct)
        {
            var generated = GeneratedName(type);
            bool overview = known.StateOf(type) == null;
            var result = new TranslationResult
            {
                HintName = generated + (overview ? ".KokeOverview.g.cs" : ".KokeSimulation.g.cs"),
            };
            var translation = new SimulationTranslation(compilation, known, compile, overview, ct);
            Diagnostic Refused(Refusal r) => Diagnostic.Create(r.Descriptor, r.Where.IsInSource ? r.Where : type.Locations[0], r.Detail);
            try
            {
                translation.Prepare(type);
            }
            catch (Refusal r)
            {
                result.Diagnostics.Add(Refused(r));
                return result;
            }
            var entries = new List<(string, RawCode)>();
            var stats = new StringBuilder();
            foreach (var (methodName, entry, required) in overview ? FrameEntry : Entries)
            {
                var method = translation.OverrideOf(type, methodName);
                if (method == null && !required) continue;
                var run = new EntryRun(translation, ct);
                try
                {
                    run.Run(method);
                    entries.Add((entry, run.Raw));
                    stats.Append("// ").Append(entry).Append(": ").Append(run.Raw.Count).Append(" raw instructions, ")
                        .Append(run.Budget.IterationsRun).Append(" loop iterations\n");
                }
                catch (Refusal r)
                {
                    result.Diagnostics.Add(Refused(r));
                    if (compile.Spent) break;
                }
            }
            if (result.Diagnostics.Count > 0) return result;
            var slots = new (Ty, string)[translation.State.Size];
            for (int i = 0; i < slots.Length; i++)
                slots[translation.SlotOf[i]] = (translation.State.Lanes[i] == Ty.F64 ? Ty.F64 : Ty.I32, translation.StateNames[i]);
            var payload = overview
                ? Payload.OfOverview(slots.Select(s => s.Item2).ToList(), translation._extras, entries[0].Item2)
                : Payload.Of(slots, translation._extras.Select(e => e.Path).ToList(), entries);
            var name = (overview ? "KokeOverview_" : "KokeSimulation_") + generated;
            var registry = overview ? "global::Koke.Policy.Sdk.Overview.OverviewPrograms" : "global::Koke.Policy.Sdk.Simulations.SimulationPrograms";
            result.Source =
                "// <auto-generated/>\n" +
                "// Koke.Policy.Translate: " + type.ToDisplayString() + "'s entries as raw KIR1 (m7-plan 4.3).\n" + stats +
                "namespace KokeGenerated\n{\n" +
                "    internal static class " + name + "\n    {\n" +
                "        [global::System.Runtime.CompilerServices.ModuleInitializer]\n" +
                "        internal static void Register() => " + registry + ".Register(\n" +
                "            typeof(" + type.ToDisplayString(SymbolDisplayFormat.FullyQualifiedFormat) + "),\n" +
                "            \"" + payload + "\");\n" +
                "    }\n}\n";
            return result;
        }

        void Prepare(INamedTypeSymbol type)
        {
            if (type.IsGenericType) throw new Refusal(Diags.Type, null, $"the generic {(Overview ? "overview frame" : "simulation")} {type.Name}");
            for (ISymbol? s = type; s is INamedTypeSymbol t; s = t.ContainingType)
            {
                if (t.DeclaredAccessibility != Accessibility.Public && t.DeclaredAccessibility != Accessibility.Internal)
                    throw new Refusal(Diags.Unsupported, null, $"{t.Name} is not internal or public (the generated code names it)");
            }
            for (var t = type; t != null && Layouts.InSource(t); t = t.BaseType) Refusal.IfInitialized(t, null);
            var stateType = Overview ? Known.OutputsOf(type)! : Known.StateOf(type)!;
            State = Layouts.Of(stateType, null);
            Input = Overview
                ? Layouts.Of(Known.OverviewFrameInput ?? throw new Refusal(Diags.Type, null, "the SDK has no OverviewFrameInput"), null)
                : Layouts.Of(Known.SimulationInput ?? throw new Refusal(Diags.Type, null, "the SDK has no SimulationInput"), null);
            if (State.Size > MaxSlots)
                throw new Refusal(Diags.TooLarge, null, $"the {(Overview ? "outputs" : "state")} {stateType.Name} holds {State.Size} values, more than kokeWM's {MaxSlots} slots");
            if (Overview && State.Lanes.Any(lane => lane != Ty.F64))
                throw new Refusal(Diags.Type, null, $"the outputs {stateType.Name} hold an int or a bool: a frame program's outputs are doubles");
            StateNames = Layouts.NamesOf(stateType, null);
            // The payload keeps 255 bytes of an output's path and the SDK finds a node's field by
            // it (CX12-2); a path Layouts cut is 256 characters, so it is refused here too.
            if (Overview && StateNames.FirstOrDefault(n => Encoding.UTF8.GetByteCount(n) > byte.MaxValue) is { } longName)
                throw new Refusal(Diags.TooLarge, null, $"the output {longName.Substring(0, System.Math.Min(longName.Length, 32))}... has a path of {Encoding.UTF8.GetByteCount(longName)} bytes in UTF-8, more than the 255 bytes a frame program's output keeps");
            SlotOf = new int[State.Size];
            int next = 0;
            for (int i = 0; i < State.Size; i++)
            {
                if (State.Lanes[i] == Ty.F64) SlotOf[i] = next++;
            }
            for (int i = 0; i < State.Size; i++)
            {
                if (State.Lanes[i] != Ty.F64) SlotOf[i] = next++;
            }
        }

        // The override of the SDK's entry `name` (the virtual slot WindowSimulation.Run calls) in
        // the type or a base of the compilation's, nearest first: not an override of a `new
        // virtual` method that hides the slot, nor of another overload (CX3-7).
        IMethodSymbol? OverrideOf(INamedTypeSymbol type, string name)
        {
            var slot = (Overview ? Known.OverviewFrame : Known.WindowSimulation)?.GetMembers(name).OfType<IMethodSymbol>().FirstOrDefault(m => m.IsVirtual || m.IsAbstract);
            if (slot == null) return null;
            for (var t = type; t != null && (Overview ? Known.OutputsOf(t) : Known.StateOf(t)) != null; t = t.BaseType)
            {
                foreach (var m in t.GetMembers(name).OfType<IMethodSymbol>())
                {
                    for (var o = m.OverriddenMethod; o != null; o = o.OverriddenMethod)
                    {
                        if (SymbolEqualityComparer.Default.Equals(o.OriginalDefinition, slot)) return m;
                    }
                }
            }
            return null;
        }

        // The generated file's and class's name for `type`: its name with '_' for what C# names
        // cannot hold, and a hash of its fully qualified name, so that A.B and A_B differ (CX3-10).
        static string GeneratedName(INamedTypeSymbol type)
        {
            var readable = new string(type.ToDisplayString().Select(c => char.IsLetterOrDigit(c) ? c : '_').ToArray());
            byte[] hash;
            using (var sha = SHA256.Create())
                hash = sha.ComputeHash(Encoding.UTF8.GetBytes(type.ToDisplayString(SymbolDisplayFormat.FullyQualifiedFormat)));
            return readable + "_" + string.Concat(hash.Take(8).Select(b => b.ToString("x2", System.Globalization.CultureInfo.InvariantCulture)));
        }
    }
}
