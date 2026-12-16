// SPDX-License-Identifier: GPL-3.0-or-later
using System.Collections.Immutable;
using System.Reflection;
using System.Runtime.Loader;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.Diagnostics;

namespace Koke.Policy.Compiler;

/// <summary>
/// The source generators a policy's compile runs (m7-plan 4.3, S2): the translator,
/// Koke.Policy.Translate, read from its file beside this assembly as an analyzer reference (a
/// project reference would bring its Roslyn into this one's: NU1608, J-5441), loaded once into the
/// host's own load context, where its Roslyn references bind to the host's.
/// </summary>
sealed class GeneratorSet
{
    /// <summary>The translator's file name.</summary>
    public const string TranslatorFile = "Koke.Policy.Translate.dll";

    GeneratorSet(ImmutableArray<ISourceGenerator> generators, Guid translatorMvid)
    {
        Generators = generators;
        TranslatorMvid = translatorMvid;
    }

    /// <summary>The generators, in the order they run.</summary>
    public ImmutableArray<ISourceGenerator> Generators { get; }

    /// <summary>The translator the host loaded (its module's MVID): a compile's result depends on it.</summary>
    public Guid TranslatorMvid { get; }

    /// <summary>The translator in <paramref name="directory"/> (by default this assembly's).</summary>
    /// <exception cref="FileNotFoundException">There is no translator there.</exception>
    /// <exception cref="InvalidOperationException">The file holds no generator.</exception>
    public static GeneratorSet Load(string? directory = null)
    {
        var path = Path.Combine(directory ?? Path.GetDirectoryName(typeof(GeneratorSet).Assembly.Location)!, TranslatorFile);
        if (!File.Exists(path)) throw new FileNotFoundException("the policy translator is not beside the compiler", path);
        var reference = new AnalyzerFileReference(path, Loader.Instance);
        var generators = reference.GetGenerators(LanguageNames.CSharp);
        if (generators.IsEmpty) throw new InvalidOperationException($"{path} holds no source generator");
        var assembly = Loader.Instance.LoadFromPath(path);
        return new GeneratorSet(generators, assembly.ManifestModule.ModuleVersionId);
    }

    // Loads analyzers into the default context: once each, and with their references bound to the host's.
    sealed class Loader : IAnalyzerAssemblyLoader
    {
        public static readonly Loader Instance = new();

        readonly Dictionary<string, Assembly> _loaded = new(StringComparer.Ordinal);

        public void AddDependencyLocation(string fullPath)
        {
        }

        public Assembly LoadFromPath(string fullPath)
        {
            lock (_loaded)
            {
                if (!_loaded.TryGetValue(fullPath, out var assembly))
                {
                    assembly = AssemblyLoadContext.Default.LoadFromAssemblyPath(fullPath);
                    _loaded[fullPath] = assembly;
                }
                return assembly;
            }
        }
    }
}
