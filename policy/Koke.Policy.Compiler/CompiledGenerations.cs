// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;

namespace Koke.Policy.Compiler;

/// <summary>
/// The host's generations of a source, compiled by Roslyn and cached (m3-plan 4.5): the
/// composition Koke.Policy.Launcher hands the host. A host whose source is not built reads
/// none of this, and loads no Roslyn.
/// </summary>
public sealed class CompiledGenerations : IGenerationSource
{
    readonly PolicyCompiler _compiler;
    readonly CompileCache _cache;
    readonly CompileIdentity _identity;

    internal CompiledGenerations(PolicyCompiler compiler, CompileCache cache, CompileIdentity identity)
    {
        _compiler = compiler;
        _cache = cache;
        _identity = identity;
    }

    /// <summary>
    /// Generations compiled against the framework and the SDK this process runs, with the
    /// translator beside this assembly, cached in the
    /// private directory <paramref name="cacheDirectory"/>; <paramref name="log"/> hears what
    /// the compiler has to say once (no targeting pack).
    /// </summary>
    /// <exception cref="UnsafeDirectoryException">The cache's directory is not private.</exception>
    /// <exception cref="IOException">It cannot be made or looked at.</exception>
    public static CompiledGenerations Open(string cacheDirectory, TextWriter log)
    {
        var cache = new CompileCache(cacheDirectory);
        var references = ReferenceSet.Load(log);
        var generators = GeneratorSet.Load();
        var compiler = new PolicyCompiler(references, generators);
        return new CompiledGenerations(compiler, cache, CompileIdentity.Of(compiler, references, generators));
    }

    /// <inheritdoc/>
    public PolicyImage? Cached(SourceSet source) =>
        _cache.Read(CacheKey.Of(source.Hash, _identity)) is { } assembly ? new PolicyImage(source, assembly) : null;

    /// <inheritdoc/>
    public Task WarmUpAsync(SourceSet source, CancellationToken ct = default) =>
        _compiler.Compiles > 0 ? Task.CompletedTask : _compiler.CompileAsync(source, ct);

    /// <inheritdoc/>
    public Task<GenerationBuild> RebuildAsync(SourceSet source, CancellationToken ct = default) => CompileAsync(source, _cache.Replace, ct);

    /// <inheritdoc/>
    public async Task<GenerationBuild> BuildAsync(SourceSet source, CancellationToken ct = default) =>
        Cached(source) is { } cached ? new GenerationBuild(source, cached, []) : await CompileAsync(source, _cache.Write, ct);

    // Compiles `source`, and hands what it compiled to to `keep`, by its key.
    async Task<GenerationBuild> CompileAsync(SourceSet source, Action<string, byte[]> keep, CancellationToken ct)
    {
        var result = await _compiler.CompileAsync(source, ct);
        if (result.Assembly is not { } assembly) return new GenerationBuild(source, null, result.Diagnostics);
        keep(CacheKey.Of(source.Hash, _identity), assembly);
        return new GenerationBuild(source, new PolicyImage(source, assembly), result.Diagnostics);
    }
}
