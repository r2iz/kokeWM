// SPDX-License-Identifier: MIT
using System.Linq;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp.Syntax;

namespace Koke.Policy.Translate
{
    /// <summary>
    /// The translator (m7-plan 4.3, ADR-032 decision 14): for each non-abstract
    /// <c>WindowSimulation&lt;TState&gt;</c> and <c>OverviewFrame&lt;TOutputs&gt;</c> of the compilation, its entries translated into KIR1's
    /// raw instructions, which a generated module initializer hands the SDK; or KOKE7xxx errors at
    /// what it cannot translate. It observes the compile's cancellation (kokeWM's host gives every
    /// compile a deadline).
    /// </summary>
    [Generator(LanguageNames.CSharp)]
    public sealed class SimulationGenerator : IIncrementalGenerator
    {
        /// <inheritdoc/>
        public void Initialize(IncrementalGeneratorInitializationContext context)
        {
            var types = context.SyntaxProvider.CreateSyntaxProvider(
                    static (node, _) => node is ClassDeclarationSyntax c && c.BaseList != null,
                    static (ctx, ct) => ctx.SemanticModel.GetDeclaredSymbol((ClassDeclarationSyntax)ctx.Node, ct) as INamedTypeSymbol)
                .Where(static t => t != null && !t.IsAbstract);
            context.RegisterSourceOutput(types.Collect().Combine(context.CompilationProvider), static (spc, pair) =>
            {
                var compile = new CompileBudget();
                var known = new KnownTypes(pair.Right);
                foreach (var type in pair.Left.Distinct<INamedTypeSymbol?>(SymbolEqualityComparer.Default).OrderBy(t => t!.ToDisplayString()))
                {
                    if (known.StateOf(type) == null && known.OutputsOf(type) == null) continue;
                    var result = SimulationTranslation.Run(pair.Right, known, type!, compile, spc.CancellationToken);
                    foreach (var d in result.Diagnostics) spc.ReportDiagnostic(d);
                    if (result.Source != null) spc.AddSource(result.HintName, result.Source);
                    if (compile.Spent) break;
                }
            });
        }
    }
}
