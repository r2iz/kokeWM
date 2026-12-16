// SPDX-License-Identifier: MIT
using System;
using System.Linq;
using System.Runtime.CompilerServices;
using Microsoft.CodeAnalysis;

namespace Koke.Policy.Translate
{
    /// <summary>
    /// The translator's refusals (m7-plan 4.3, J-5436): a white list, so that what it does not
    /// know is KOKE7099. One error per entry, at the construct it refuses.
    /// </summary>
    static class Diags
    {
        static DiagnosticDescriptor E(string id, string title) =>
            new DiagnosticDescriptor(id, title, title + ": {0}", "Koke.Translate", DiagnosticSeverity.Error, isEnabledByDefault: true);

        public static readonly DiagnosticDescriptor Recursion = E("KOKE7001", "Recursion is not translatable");
        public static readonly DiagnosticDescriptor Loop = E("KOKE7002", "Only `for` loops with constant bounds are translatable");
        public static readonly DiagnosticDescriptor LoopBound = E("KOKE7003", "The loop's condition is not a constant after unrolling");
        public static readonly DiagnosticDescriptor Alloc = E("KOKE7004", "Allocation is not translatable");
        public static readonly DiagnosticDescriptor Exceptions = E("KOKE7005", "Exceptions are not translatable");
        public static readonly DiagnosticDescriptor Virtual = E("KOKE7006", "Virtual and interface calls are not translatable");
        public static readonly DiagnosticDescriptor Outside = E("KOKE7007", "State outside the entry's own is not translatable");
        public static readonly DiagnosticDescriptor Str = E("KOKE7008", "Strings are not translatable");
        public static readonly DiagnosticDescriptor Lambda = E("KOKE7009", "Lambdas, delegates and local functions are not translatable");
        public static readonly DiagnosticDescriptor NotBuiltIn = E("KOKE7010", "The call is neither one of the translator's built-ins nor a method of this compilation");
        public static readonly DiagnosticDescriptor Checked = E("KOKE7011", "Checked arithmetic is not translatable");
        public static readonly DiagnosticDescriptor RunTimeRef = E("KOKE7012", "A reference chosen at run time is not translatable");
        public static readonly DiagnosticDescriptor Type = E("KOKE7013", "The type is not translatable");
        public static readonly DiagnosticDescriptor TooLarge = E("KOKE7014", "The translated entry is too large");
        public static readonly DiagnosticDescriptor Index = E("KOKE7015", "The index is outside the fixed array");
        public static readonly DiagnosticDescriptor DynamicIndex = E("KOKE7016", "The index is not a constant after unrolling");
        public static readonly DiagnosticDescriptor Return = E("KOKE7017", "`return` only as a method's last statement");
        public static readonly DiagnosticDescriptor DotNetHypot = E("KOKE7018", ".NET's hypot is not translatable; write SimulationMath.Hypot");
        public static readonly DiagnosticDescriptor Unsupported = E("KOKE7099", "The construct is not translatable");
    }

    /// <summary>Why an entry cannot be translated: the first refusal ends it.</summary>
    sealed class Refusal : Exception
    {
        public Refusal(DiagnosticDescriptor descriptor, IOperation? at, string detail)
            : base(detail)
        {
            Descriptor = descriptor;
            Where = at?.Syntax.GetLocation() ?? Location.None;
            Detail = detail;
        }

        public DiagnosticDescriptor Descriptor { get; }

        public Location Where { get; }

        public string Detail { get; }

        /// <summary>
        /// Refuses (KOKE7007) a type with an explicit static constructor (CX3-6): C# runs it before
        /// the first call into the type (a throw there is a TypeInitializationException), and the
        /// translated program would not. Field initializers alone declare no explicit one.
        /// </summary>
        public static void IfInitialized(INamedTypeSymbol type, IOperation? at)
        {
            if (type.StaticConstructors.Any(c => !c.IsImplicitlyDeclared))
                throw new Refusal(Diags.Outside, at, $"{type.Name} has a static constructor, which C# runs before the first call into it (type initialization is not translatable)");
        }

        /// <summary>
        /// Refuses (KOKE7014) when the thread's stack is nearly spent: the translator recurses over
        /// the source's trees and types, and a source nested past the stack is refused, not a crash
        /// of the host (a stack overflow cannot be caught).
        /// </summary>
        public static void IfTooDeep(IOperation? at)
        {
            try
            {
                RuntimeHelpers.EnsureSufficientExecutionStack();
            }
            catch (InsufficientExecutionStackException)
            {
                throw new Refusal(Diags.TooLarge, at, "nested too deeply");
            }
        }
    }
}
