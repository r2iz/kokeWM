// SPDX-License-Identifier: MIT
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using Microsoft.CodeAnalysis;

namespace Koke.Policy.Translate
{
    /// <summary>How a value of a type is held: its lanes, its fields' places, an inline array's elements.</summary>
    sealed class Layout
    {
        public Layout(Ty[] lanes, Dictionary<string, (int Off, ITypeSymbol Type)> fields, int length, ITypeSymbol? element)
        {
            Lanes = lanes;
            Fields = fields;
            Length = length;
            Element = element;
        }

        public Ty[] Lanes { get; }

        public Dictionary<string, (int Off, ITypeSymbol Type)> Fields { get; }

        /// <summary>An inline array's length (0 for any other type).</summary>
        public int Length { get; }

        public ITypeSymbol? Element { get; }

        public int Size => Lanes.Length;
    }

    /// <summary>
    /// The layouts of the types an entry holds (m7-plan 4.3): double, int and bool; the SDK's
    /// value types by a fixed table (Vec2, Edges, SimulationInput: their bodies are metadata the
    /// translator cannot read, J-5416); the compilation's own structs by their fields, inline
    /// arrays by their length. Anything else is KOKE7013 (an array or a class KOKE7004; a struct of
    /// explicit layout, whose fields may overlap, too). A type nested past the thread's stack, or
    /// more than <see cref="Budget.TypeVisits"/> types laid out or named, is KOKE7014; the walks
    /// observe the compile's cancellation.
    /// </summary>
    sealed class Layouts
    {
        public const string Sdk = "Koke.Policy.Sdk.Simulations.";

        /// <summary>The namespace of the SDK's overview frame types.</summary>
        public const string Overview = "Koke.Policy.Sdk.Overview.";

        readonly Compilation _compilation;
        readonly KnownTypes _types;
        readonly CancellationToken _ct;
        readonly Dictionary<ITypeSymbol, Layout> _known = new Dictionary<ITypeSymbol, Layout>(SymbolEqualityComparer.Default);
        readonly HashSet<ITypeSymbol> _making = new HashSet<ITypeSymbol>(SymbolEqualityComparer.Default);
        int _visits;

        public Layouts(Compilation compilation, KnownTypes types, CancellationToken ct)
        {
            _compilation = compilation;
            _types = types;
            _ct = ct;
        }

        ITypeSymbol Double => _compilation.GetSpecialType(SpecialType.System_Double);

        // The type of the SDK type's field `name` (the SDK's own Vec2 and Edges, whatever a source names so).
        static ITypeSymbol FieldType(ITypeSymbol type, string name) =>
            type.GetMembers(name).OfType<IFieldSymbol>().FirstOrDefault()?.Type ?? throw new Refusal(Diags.Type, null, $"the SDK's {type.Name} has no {name}");

        // One more type laid out or named (CX3-1): the walks are bounded however the types share.
        void Visit(IOperation? at)
        {
            _ct.ThrowIfCancellationRequested();
            if (++_visits > Budget.TypeVisits)
                throw new Refusal(Diags.TooLarge, at, $"more than {Budget.TypeVisits} types laid out or named");
        }

        public Layout Of(ITypeSymbol type, IOperation? at)
        {
            if (_known.TryGetValue(type, out var known)) return known;
            Refusal.IfTooDeep(at);
            Visit(at);
            if (!_making.Add(type)) throw new Refusal(Diags.Type, at, $"{type.ToDisplayString()} holds itself");
            try
            {
                var layout = Make(type, at);
                if (layout.Size > Budget.TypeLanes)
                    throw new Refusal(Diags.TooLarge, at, $"{type.ToDisplayString()} holds {layout.Size} values, more than {Budget.TypeLanes}");
                _known[type] = layout;
                return layout;
            }
            finally
            {
                _making.Remove(type);
            }
        }

        Layout Make(ITypeSymbol type, IOperation? at)
        {
            switch (type.SpecialType)
            {
                case SpecialType.System_Double: return Scalar(Ty.F64);
                case SpecialType.System_Int32: return Scalar(Ty.I32);
                case SpecialType.System_Boolean: return Scalar(Ty.Bool);
                case SpecialType.System_String: throw new Refusal(Diags.Str, at, "a string");
            }
            var fields = new List<(string Name, ITypeSymbol Type)>();
            switch (_types.NameOf(type))
            {
                case Sdk + "Vec2":
                    fields.Add(("X", Double));
                    fields.Add(("Y", Double));
                    return Struct(fields, at);
                case Sdk + "Edges":
                    foreach (var edge in new[] { "Left", "Top", "Right", "Bottom" }) fields.Add((edge, Double));
                    return Struct(fields, at);
                case Sdk + "SimulationInput":
                    // The order of the contract's SimulationSymbol (freeze table 1.3): lane i is symbol i + 1.
                    foreach (var field in new[] { "Rest", "Anchor", "Pointer", "PointerVelocity" }) fields.Add((field, FieldType(type, field)));
                    fields.Add(("Dt", Double));
                    fields.Add(("Scale", Double));
                    return Struct(fields, at);
                case Overview + "OverviewFrameInput":
                    // The order of the contract's OverviewSymbol (freeze table 1.4): lane i is symbol i + 1.
                    foreach (var field in new[] { "Open", "Index", "Count", "Choice", "ChoiceMotion", "DragX", "DragY", "Wheel", "OutputWidth", "OutputHeight" })
                        fields.Add((field, Double));
                    fields.Add(("Item", FieldType(type, "Item")));
                    fields.Add(("Rows", Double));
                    fields.Add(("Columns", Double));
                    return Struct(fields, at);
                case Overview + "Homography":
                    foreach (var field in new[] { "M11", "M12", "M13", "M21", "M22", "M23", "M31", "M32", "M33" }) fields.Add((field, Double));
                    return Struct(fields, at);
                case Overview + "OverviewTint":
                    fields.Add(("Brightness", Double));
                    fields.Add(("Alpha", Double));
                    return Struct(fields, at);
            }
            if (type.TypeKind == TypeKind.Array) throw new Refusal(Diags.Alloc, at, $"an array, {type.ToDisplayString()}");
            if (type.TypeKind != TypeKind.Struct || !InSource(type) || type is INamedTypeSymbol { IsGenericType: true })
                throw new Refusal(type.TypeKind == TypeKind.Class ? Diags.Alloc : Diags.Type, at, type.ToDisplayString());
            var own = type.GetMembers().OfType<IFieldSymbol>().Where(f => !f.IsStatic && !f.IsConst).ToList();
            if (Explicit(type, own))
                throw new Refusal(Diags.Type, at, $"{type.ToDisplayString()} is of explicit layout (its fields may overlap)");
            var inline = type.GetAttributes().FirstOrDefault(a => a.AttributeClass?.ToDisplayString() == "System.Runtime.CompilerServices.InlineArrayAttribute");
            if (inline != null && inline.ConstructorArguments.Length == 1 && inline.ConstructorArguments[0].Value is int length && own.Count == 1)
                return Array(own[0].Type, length, at);
            foreach (var f in own) fields.Add((f.Name, f.Type));
            return Struct(fields, at);
        }

        // [StructLayout(LayoutKind.Explicit)], or a field with [FieldOffset] (CX3-4).
        static bool Explicit(ITypeSymbol type, List<IFieldSymbol> fields) =>
            type.GetAttributes().Any(a => a.AttributeClass?.ToDisplayString() == "System.Runtime.InteropServices.StructLayoutAttribute"
                && a.ConstructorArguments.Length == 1 && a.ConstructorArguments[0].Value is object kind
                && System.Convert.ToInt32(kind, System.Globalization.CultureInfo.InvariantCulture) == (int)System.Runtime.InteropServices.LayoutKind.Explicit)
            || fields.Any(f => f.GetAttributes().Any(a => a.AttributeClass?.ToDisplayString() == "System.Runtime.InteropServices.FieldOffsetAttribute"));

        static Layout Scalar(Ty type) =>
            new Layout(new[] { type }, new Dictionary<string, (int, ITypeSymbol)>(), 0, null);

        Layout Struct(List<(string Name, ITypeSymbol Type)> fields, IOperation? at)
        {
            var lanes = new List<Ty>();
            var places = new Dictionary<string, (int, ITypeSymbol)>();
            foreach (var (name, fieldType) in fields)
            {
                var inner = Of(fieldType, at);
                places[name] = (lanes.Count, fieldType);
                lanes.AddRange(inner.Lanes);
                if (lanes.Count > Budget.TypeLanes)
                    throw new Refusal(Diags.TooLarge, at, $"a struct of more than {Budget.TypeLanes} values");
            }
            return new Layout(lanes.ToArray(), places, 0, null);
        }

        Layout Array(ITypeSymbol element, int length, IOperation? at)
        {
            if (length <= 0) throw new Refusal(Diags.Type, at, $"an inline array of {length}");
            var inner = Of(element, at);
            if (inner.Size == 0) return new Layout(System.Array.Empty<Ty>(), new Dictionary<string, (int, ITypeSymbol)>(), length, element);
            if ((long)inner.Size * length > Budget.TypeLanes)
                throw new Refusal(Diags.TooLarge, at, $"an inline array of more than {Budget.TypeLanes} values");
            var lanes = new List<Ty>();
            for (int i = 0; i < length; i++) lanes.AddRange(inner.Lanes);
            return new Layout(lanes.ToArray(), new Dictionary<string, (int, ITypeSymbol)>(), length, element);
        }

        /// <summary>The longest lane name kept: the payload keeps 255 bytes of a name, which come from its first 255 characters.</summary>
        const int NameLength = 256;

        /// <summary>
        /// Each lane's path from a value of <paramref name="type"/> (<c>Position[3].X</c>), cut at
        /// <see cref="NameLength"/> characters. Made only for the state, whose slots are bounded,
        /// so that the names of a deep type's every level are never all held.
        /// </summary>
        public string[] NamesOf(ITypeSymbol type, IOperation? at)
        {
            var names = new List<string>(Of(type, at).Size);
            AddNames(type, "", names, at);
            return names.ToArray();
        }

        void AddNames(ITypeSymbol type, string path, List<string> names, IOperation? at)
        {
            Refusal.IfTooDeep(at);
            var layout = Of(type, at);
            // What holds no lane has no name: its paths are not walked (CX3-1).
            if (layout.Size == 0) return;
            Visit(at);
            if (layout.Element is { } element)
            {
                for (int i = 0; i < layout.Length; i++) AddNames(element, Cut(path + "[" + i + "]"), names, at);
            }
            else if (layout.Fields.Count > 0)
            {
                foreach (var field in layout.Fields.OrderBy(f => f.Value.Off))
                    AddNames(field.Value.Type, Cut(path.Length == 0 ? field.Key : path + "." + field.Key), names, at);
            }
            else if (layout.Size == 1)
            {
                names.Add(path);
            }
        }

        static string Cut(string name) => name.Length <= NameLength ? name : name.Substring(0, NameLength);

        public bool InSource(ISymbol symbol) =>
            symbol.DeclaringSyntaxReferences.Length > 0 && SymbolEqualityComparer.Default.Equals(symbol.ContainingAssembly, _compilation.Assembly);
    }
}
