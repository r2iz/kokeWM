// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.RegularExpressions;
using Koke.Policy.Compiler;
using Koke.Policy.Host;
using Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>One compiler for the compiler's tests: Roslyn warms up once.</summary>
public sealed class CompilerFixture : IDisposable
{
    internal ReferenceSet References { get; } = ReferenceSet.Load(TextWriter.Null);

    internal GeneratorSet Generators { get; } = GeneratorSet.Load();

    internal PolicyCompiler Compiler { get; }

    public CompilerFixture()
    {
        Compiler = new PolicyCompiler(References, Generators);
    }

    public void Dispose() => Compiler.Dispose();
}

/// <summary>
/// The policy compiler (m3-plan 3.29–3.31, H2): Roslyn on a thread of its own, the targeting
/// pack's references (else the runtime's), the SDK as the host loaded it, diagnostics by path,
/// line and column, and a cache keyed by the source and what it was compiled against.
/// </summary>
public class CompilerTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    static readonly CompileIdentity Identity = new(
        SdkMvid: Guid.Parse("00000000-0000-0000-0000-000000000001"),
        WireMvid: Guid.Parse("00000000-0000-0000-0000-000000000002"),
        DefaultsMvid: Guid.Parse("00000000-0000-0000-0000-000000000004"),
        TranslatorMvid: Guid.Parse("00000000-0000-0000-0000-000000000005"),
        Roslyn: "5.9.0",
        Language: "14.0",
        Defines: "",
        References: "targeting pack 11.0.1");

    [Fact]
    public async Task ASourceCompilesIntoAnImageThatLoadsAsAGeneration()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        var result = await shared.Compiler.CompileAsync(source);
        Assert.DoesNotContain(result.Diagnostics, d => d.Contains(": error "));
        var generation = new GenerationLoader().Load(1, new PolicyImage(source, result.Assembly!), new PolicyContext());
        var decision = generation.Policy.Decide(new World(), new Request.Manage(new WindowId(1, 0), new ManageHints()));
        Assert.Equal(new Reply.Manage(12, 34, null, WindowState.Normal, true, DecorationMode.Client), decision.Reply);
    }

    [Fact]
    public async Task CompileErrorsAreReportedByPathLineAndColumn()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "DoesNotCompile");
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Null(result.Assembly);
        var error = Assert.Single(result.Diagnostics);
        Assert.Matches($@"^{Regex.Escape(source.Directory)}/DoesNotCompile\.cs\(9,\d+\): error CS0117: ", error);
    }

    [Fact]
    public async Task TheCompilerRunsOnAThreadOfItsOwnAndBuildsNothingConcurrently()
    {
        using var dir = new TempDir();
        Assert.False(shared.Compiler.Options.ConcurrentBuild);
        await shared.Compiler.CompileAsync(Samples.Source(dir, "BindsNothing"));
        Assert.Equal(PolicyCompiler.ThreadName, shared.Compiler.LastThread);
        Assert.NotEqual(PolicyCompiler.ThreadName, Thread.CurrentThread.Name);
    }

    [Fact]
    public void TheReferencesComeFromTheTargetingPack()
    {
        var log = new StringWriter();
        var references = ReferenceSet.Load(log);
        Assert.StartsWith($"targeting pack {Environment.Version.ToString(2)}.", references.Kind);
        Assert.Contains(references.References, r => r.Display?.EndsWith("System.Runtime.dll") == true);
        Assert.Equal("", log.ToString());
    }

    /// <summary>Without a targeting pack, the running runtime's assemblies do, said once (m3-plan 3.30).</summary>
    [Fact]
    public async Task WithoutTheTargetingPackTheRuntimesAssembliesAreReferencedWithAWarning()
    {
        using var dir = new TempDir();
        var runtime = dir.Sub("dotnet/shared/Microsoft.NETCore.App/11.0.1");
        Directory.CreateDirectory(runtime);
        var log = new StringWriter();
        var references = ReferenceSet.Load(log, runtime);
        Assert.StartsWith("runtime ", references.Kind);
        Assert.Contains("no targeting pack", Assert.Single(log.ToString().Split(Environment.NewLine, StringSplitOptions.RemoveEmptyEntries)));
        using var compiler = new PolicyCompiler(references, shared.Generators);
        var result = await compiler.CompileAsync(Samples.Source(dir, "Binds"));
        Assert.NotNull(result.Assembly);
    }

    /// <summary>
    /// The SDK is referenced as the host loaded it, not read again from its file (m3-plan 3.30,
    /// A10): a package update under a running host does not make its compilations disagree with it.
    /// </summary>
    [Fact]
    public void TheSdkIsReferencedAsTheHostLoadedIt()
    {
        Assert.Equal(typeof(IPolicy).Assembly.ManifestModule.ModuleVersionId, shared.References.SdkMvid);
        Assert.Equal(typeof(Koke.Policy.Wire.FrameReader).Assembly.ManifestModule.ModuleVersionId, shared.References.WireMvid);
        Assert.Equal(typeof(Koke.Policy.Defaults.DefaultDecoration).Assembly.ManifestModule.ModuleVersionId, shared.References.DefaultsMvid);
    }

    /// <summary>A policy's source is compiled against the default package too (m6-plan K6), as the host loaded it.</summary>
    [Fact]
    public async Task ASourceMayDeclareTheDefaultPackagesDecoration()
    {
        var defaults = typeof(Koke.Policy.Defaults.DefaultDecoration).Assembly;
        Assert.Contains(shared.References.References, r => r.Display == defaults.Location);
        using var dir = new TempDir();
        var result = await shared.Compiler.CompileAsync(Samples.Source(dir, "DecoratesWithTheDefaultPackage"));
        Assert.Empty(result.Diagnostics);
    }

    [Fact]
    public void TheCacheKeyChangesWithEachOfItsInputs()
    {
        const string hash = "aa";
        string[] keys =
        [
            CacheKey.Of(hash, Identity),
            CacheKey.Of("ab", Identity),
            CacheKey.Of(hash, Identity with { SdkMvid = Guid.Parse("00000000-0000-0000-0000-000000000003") }),
            CacheKey.Of(hash, Identity with { WireMvid = Guid.Parse("00000000-0000-0000-0000-000000000003") }),
            CacheKey.Of(hash, Identity with { DefaultsMvid = Guid.Parse("00000000-0000-0000-0000-000000000003") }),
            CacheKey.Of(hash, Identity with { TranslatorMvid = Guid.Parse("00000000-0000-0000-0000-000000000003") }),
            CacheKey.Of(hash, Identity with { Roslyn = "5.9.1" }),
            CacheKey.Of(hash, Identity with { Language = "15.0" }),
            CacheKey.Of(hash, Identity with { Defines = "DEBUG" }),
            CacheKey.Of(hash, Identity with { References = "runtime 11.0.1" }),
        ];
        Assert.Equal(keys.Length, keys.Distinct().Count());
        Assert.Equal(CacheKey.Of(hash, Identity), CacheKey.Of(hash, Identity with { }));
        Assert.All(keys, key => Assert.Matches("^[0-9a-f]{64}$", key));
    }

    /// <summary>The cache is a private directory: made 0700, and refused when another can write it or it is a link.</summary>
    [Fact]
    public void TheCacheIsAPrivateDirectory()
    {
        using var dir = new TempDir();
        var made = dir.Sub("made/cache");
        _ = new CompileCache(made);
        Assert.Equal(UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute, File.GetUnixFileMode(made));

        var open = dir.Sub("open");
        Directory.CreateDirectory(open);
        File.SetUnixFileMode(open, (UnixFileMode)0b111_111_111);
        Assert.Throws<UnsafeDirectoryException>(() => new CompileCache(open));

        var link = dir.Sub("link");
        File.CreateSymbolicLink(link, made);
        Assert.Throws<UnsafeDirectoryException>(() => new CompileCache(link));
    }

    [Fact]
    public void TheCacheGivesBackWhatWasWritten()
    {
        using var dir = new TempDir();
        var cache = new CompileCache(dir.Sub("cache"));
        var key = CacheKey.Of("aa", Identity);
        Assert.Null(cache.Read(key));
        cache.Write(key, [1, 2, 3]);
        Assert.Equal([1, 2, 3], cache.Read(key));
        Assert.Null(cache.Read(CacheKey.Of("ab", Identity)));
    }

    [Fact]
    public async Task ABuildOfASourceTheCacheHoldsDoesNotCompile()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        var generations = new CompiledGenerations(shared.Compiler, new CompileCache(dir.Sub("cache")), Identity);
        Assert.Null(generations.Cached(source));
        int compiles = shared.Compiler.Compiles;
        var first = await generations.BuildAsync(source);
        var again = await generations.BuildAsync(source);
        Assert.Equal(compiles + 1, shared.Compiler.Compiles);
        Assert.Equal(first.Image!.Assembly, again.Image!.Assembly);
        Assert.Equal(first.Image.Assembly, generations.Cached(source)?.Assembly);
    }

    /// <summary>
    /// The last good source compiled against another SDK is not taken from the cache but compiled
    /// again (m3-plan 3.31, A10): the cache's key holds the SDK's MVID.
    /// </summary>
    [Fact]
    public async Task ASourceCompiledAgainstAnotherSdkIsCompiledAgain()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        var before = new CompiledGenerations(shared.Compiler, new CompileCache(dir.Sub("cache")), Identity);
        Assert.NotNull((await before.BuildAsync(source)).Image);

        var after = new CompiledGenerations(
            shared.Compiler, new CompileCache(dir.Sub("cache")), Identity with { SdkMvid = Guid.Parse("00000000-0000-0000-0000-000000000009") });
        Assert.Null(after.Cached(source));
        int compiles = shared.Compiler.Compiles;
        Assert.NotNull((await after.BuildAsync(source)).Image);
        Assert.Equal(compiles + 1, shared.Compiler.Compiles);
        Assert.NotNull(after.Cached(source));
    }

    /// <summary>A rebuild compiles a source the cache holds, and takes the place of what it held (a broken assembly, say).</summary>
    [Fact]
    public async Task ARebuildReplacesWhatTheCacheHolds()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        var cache = new CompileCache(dir.Sub("cache"));
        var key = CacheKey.Of(source.Hash, Identity);
        cache.Write(key, [1]);
        var generations = new CompiledGenerations(shared.Compiler, cache, Identity);
        Assert.Equal([1], (await generations.BuildAsync(source)).Image!.Assembly);

        var rebuilt = await generations.RebuildAsync(source);
        Assert.NotEqual([1], rebuilt.Image!.Assembly);
        Assert.Equal(rebuilt.Image.Assembly, cache.Read(key));
        Assert.Single(Directory.EnumerateFileSystemEntries(Path.Combine(dir.Sub("cache"), key)));
    }

    /// <summary>A rebuild of a source the cache does not hold caches it as a build does; it writes through no link.</summary>
    [Fact]
    public void AReplacementIsCachedInAPrivateEntry()
    {
        using var dir = new TempDir();
        var cache = new CompileCache(dir.Sub("cache"));
        cache.Replace("aa", [1]);
        Assert.Equal([1], cache.Read("aa"));
        Directory.CreateSymbolicLink(Path.Combine(dir.Sub("cache"), "bb"), Directory.CreateDirectory(dir.Sub("elsewhere")).FullName);
        Assert.Throws<UnsafeDirectoryException>(() => cache.Replace("bb", [2]));
        Assert.Empty(Directory.EnumerateFileSystemEntries(dir.Sub("elsewhere")));
    }

    /// <summary>A rebuild that does not compile leaves what the cache holds.</summary>
    [Fact]
    public async Task ARebuildThatDoesNotCompileLeavesTheCache()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "DoesNotCompile");
        var cache = new CompileCache(dir.Sub("cache"));
        var key = CacheKey.Of(source.Hash, Identity);
        cache.Write(key, [1]);
        Assert.Null((await new CompiledGenerations(shared.Compiler, cache, Identity).RebuildAsync(source)).Image);
        Assert.Equal([1], cache.Read(key));
    }

    [Fact]
    public async Task ASourceThatDoesNotCompileIsNotCached()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "DoesNotCompile");
        var generations = new CompiledGenerations(shared.Compiler, new CompileCache(dir.Sub("cache")), Identity);
        var build = await generations.BuildAsync(source);
        Assert.Null(build.Image);
        Assert.NotEmpty(build.Diagnostics);
        Assert.Null(generations.Cached(source));
    }

    /// <summary>
    /// H5: a warm-up compiles a source once, on the compiler's thread, unless the compiler compiled
    /// something already (a cache that held everything at the start compiled nothing); it caches
    /// nothing.
    /// </summary>
    [Fact]
    public async Task AWarmUpCompilesOnceWhenNothingWasCompiled()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        using var compiler = new PolicyCompiler(shared.References, shared.Generators);
        var generations = new CompiledGenerations(compiler, new CompileCache(dir.Sub("cache")), Identity);
        await generations.WarmUpAsync(source);
        Assert.Equal(1, compiler.Compiles);
        Assert.Equal(PolicyCompiler.ThreadName, compiler.LastThread);
        Assert.Null(generations.Cached(source));
        await generations.WarmUpAsync(source);
        Assert.Equal(1, compiler.Compiles);
    }
}
