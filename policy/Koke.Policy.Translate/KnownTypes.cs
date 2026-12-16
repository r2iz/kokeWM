// SPDX-License-Identifier: MIT
using System.Collections.Generic;
using System.Linq;
using Microsoft.CodeAnalysis;

namespace Koke.Policy.Translate
{
    /// <summary>
    /// The types the translator knows by their names (CX3-5), as the referenced assemblies have
    /// them: .NET's Math, double and MidpointRounding (in double's assembly), and the SDK's Vec2,
    /// Edges, SimulationInput, SimulationMath and WindowSimulation&lt;TState&gt;, and its overview
    /// frame's OverviewFrameInput, Homography, OverviewTint and OverviewFrame&lt;TOutputs&gt;. A source's own type
    /// of one of those names, which C# prefers (warning CS0436), is none of them: it is the
    /// compilation's, inlined and laid out by its own members.
    /// </summary>
    sealed class KnownTypes
    {
        /// <summary>The SDK's assembly, by name: a source cannot be it.</summary>
        const string SdkAssembly = "Koke.Policy.Sdk";

        readonly Dictionary<ITypeSymbol, string> _names = new Dictionary<ITypeSymbol, string>(SymbolEqualityComparer.Default);

        public KnownTypes(Compilation compilation)
        {
            var core = compilation.GetSpecialType(SpecialType.System_Double).ContainingAssembly;
            var sdk = compilation.References
                .Select(compilation.GetAssemblyOrModuleSymbol)
                .OfType<IAssemblySymbol>()
                .FirstOrDefault(a => a.Name == SdkAssembly);
            foreach (var name in new[] { "System.Math", "System.Double", "System.MidpointRounding" }) Add(core, name);
            foreach (var name in new[] { "Vec2", "Edges", "SimulationInput", "SimulationMath" }) Add(sdk, Layouts.Sdk + name);
            SimulationInput = sdk?.GetTypeByMetadataName(Layouts.Sdk + "SimulationInput");
            WindowSimulation = sdk?.GetTypeByMetadataName(Layouts.Sdk + "WindowSimulation`1");
            foreach (var name in new[] { "OverviewFrameInput", "Homography", "OverviewTint" }) Add(sdk, Layouts.Overview + name);
            OverviewFrameInput = sdk?.GetTypeByMetadataName(Layouts.Overview + "OverviewFrameInput");
            OverviewFrame = sdk?.GetTypeByMetadataName(Layouts.Overview + "OverviewFrame`1");
        }

        /// <summary>The SDK's OverviewFrameInput (null: no SDK).</summary>
        public INamedTypeSymbol? OverviewFrameInput { get; }

        /// <summary>The SDK's OverviewFrame&lt;TOutputs&gt;, unconstructed (null: no SDK).</summary>
        public INamedTypeSymbol? OverviewFrame { get; }

        /// <summary>The outputs type of an overview frame program (a class derived from the SDK's OverviewFrame&lt;TOutputs&gt;), or null for any other type.</summary>
        public ITypeSymbol? OutputsOf(INamedTypeSymbol? type)
        {
            for (var b = type?.BaseType; b != null; b = b.BaseType)
            {
                if (b.IsGenericType && SymbolEqualityComparer.Default.Equals(b.ConstructedFrom, OverviewFrame)) return b.TypeArguments[0];
            }
            return null;
        }

        /// <summary>The SDK's SimulationInput (null: the compilation does not reference the SDK).</summary>
        public INamedTypeSymbol? SimulationInput { get; }

        /// <summary>The SDK's WindowSimulation&lt;TState&gt;, unconstructed (null: no SDK).</summary>
        public INamedTypeSymbol? WindowSimulation { get; }

        /// <summary>The display name of <paramref name="type"/> (<c>System.Math</c>, <c>double</c>) when it is one of the known types, else null.</summary>
        public string? NameOf(ITypeSymbol? type) =>
            type != null && _names.TryGetValue(type, out var name) ? name : null;

        /// <summary>The state type of a simulation (a class derived from the SDK's WindowSimulation&lt;TState&gt;), or null for any other type.</summary>
        public ITypeSymbol? StateOf(INamedTypeSymbol? type)
        {
            for (var b = type?.BaseType; b != null; b = b.BaseType)
            {
                if (b.IsGenericType && SymbolEqualityComparer.Default.Equals(b.ConstructedFrom, WindowSimulation)) return b.TypeArguments[0];
            }
            return null;
        }

        void Add(IAssemblySymbol? assembly, string metadataName)
        {
            if (assembly?.GetTypeByMetadataName(metadataName) is { } type) _names[type] = type.ToDisplayString();
        }
    }
}
