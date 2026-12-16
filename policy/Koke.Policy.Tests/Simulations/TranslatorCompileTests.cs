// SPDX-License-Identifier: GPL-3.0-or-later
using System.Reflection.Metadata;
using System.Reflection.PortableExecutable;
using System.Text.RegularExpressions;
using Koke.Policy.Compiler;
using Koke.Policy.Host;
using Microsoft.CodeAnalysis;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// The host's compile runs the translator (m7-plan 4.3, J-5415, J-5441): read from its file beside
/// the compiler, run before Emit, its refusals formatted as the compiler's own diagnostics and
/// failing the compile, its MVID in what a cached compile depends on; and every compile has a
/// deadline, past which it stops and fails while the policy that runs goes on.
/// </summary>
public class TranslatorCompileTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    const string Moves = """
        using Koke.Policy.Sdk.Simulations;

        public struct Box { public double X; }

        public sealed class Moves : WindowSimulation<Box>
        {
            protected override void Step(ref Box b, in SimulationInput i)
            {
                b.X += i.Dt;
            }
        }
        """;

    /// <summary>The translator is the file beside the compiler, loaded as the host loaded it, and its MVID is the compile's.</summary>
    [Fact]
    public void TheTranslatorIsTheFileBesideTheCompilerAndItsMvidIsInTheIdentity()
    {
        var path = Path.Combine(Path.GetDirectoryName(typeof(PolicyCompiler).Assembly.Location)!, GeneratorSet.TranslatorFile);
        using var file = new PEReader(File.OpenRead(path));
        var reader = file.GetMetadataReader();
        Assert.Equal(reader.GetGuid(reader.GetModuleDefinition().Mvid), shared.Generators.TranslatorMvid);
        Assert.Contains(shared.Generators.Generators, g => g.GetGeneratorType().FullName == "Koke.Policy.Translate.SimulationGenerator");
        Assert.Equal(shared.Generators.TranslatorMvid, CompileIdentity.Of(shared.Compiler, shared.References, shared.Generators).TranslatorMvid);
    }

    /// <summary>A simulation compiles with its programs: the generated module initializer registered them.</summary>
    [Fact]
    public async Task ASimulationCompilesWithItsTranslatedPrograms()
    {
        var translated = await Translated.CompileAsync(shared, Moves);
        var programs = translated.Of("Moves").Programs;
        Assert.Equal(["grab", "init", "release", "step"], programs.Entries.Keys.Order());
        Assert.Equal(["X"], programs.SlotNames);
        Assert.Contains("add.f64", Effects.Kir1Listing.Of(programs.Entries["step"].Code));
    }

    /// <summary>
    /// The SDK's registry of translated programs does not keep a generation alive (the host counts
    /// the generations it let go that are still alive, ADR-023 decision 5): a simulation's
    /// assembly, registered and asked for, unloads.
    /// </summary>
    [Fact]
    public async Task TheRegistryKeepsNoGenerationAlive()
    {
        var (image, diagnostics) = await Translated.DiagnosticsAsync(shared, Moves);
        Assert.True(image is not null, string.Join("\n", diagnostics));
        var unloaded = LoadAndLetGo(image!);
        for (int i = 0; i < 20 && unloaded.IsAlive; i++)
        {
            GC.Collect();
            GC.WaitForPendingFinalizers();
        }
        Assert.False(unloaded.IsAlive, "the simulation's load context is still alive");
    }

    [System.Runtime.CompilerServices.MethodImpl(System.Runtime.CompilerServices.MethodImplOptions.NoInlining)]
    static WeakReference LoadAndLetGo(byte[] image)
    {
        var context = new System.Runtime.Loader.AssemblyLoadContext("koke-simulation-unload", isCollectible: true);
        var type = context.LoadFromStream(new MemoryStream(image)).GetType("Moves", throwOnError: true)!;
        Assert.NotEmpty(Koke.Policy.Sdk.Simulations.SimulationPrograms.Of(type).Entries);
        context.Unload();
        return new WeakReference(context);
    }

    /// <summary>A refusal fails the compile and says where, as the compiler's errors do.</summary>
    [Fact]
    public async Task ARefusalFailsTheCompileWithItsPlace()
    {
        var (image, diagnostics) = await Translated.DiagnosticsAsync(shared, Moves.Replace("b.X += i.Dt;", "while (b.X < 1) b.X += i.Dt;"));
        Assert.Null(image);
        var error = Assert.Single(diagnostics, d => d.Contains(": error "));
        Assert.Matches(@"/Policy\.cs\(9,\d+\): error KOKE7002: Only `for` loops with constant bounds are translatable: while \(b\.X < 1\)", error);
    }

    /// <summary>
    /// A simulation the translator takes may still be past kokeWM's caps (P0-1's plausible loop of
    /// 4,096 iterations with a run-time if: 16,384 values): it compiles, and the SDK refuses its
    /// programs when they are asked for, naming the entry.
    /// </summary>
    [Fact]
    public async Task AProgramPastKokeWmsCapsIsRefusedWhenAskedFor()
    {
        var translated = await Translated.CompileAsync(shared, Samples.Text("Simulations/Loop4096"));
        var refused = Assert.Throws<Koke.Policy.Sdk.Simulations.SimulationException>(() => translated.Of("Samples.Loop4096"));
        Assert.Contains("Loop4096's step program", refused.Message);
    }

    /// <summary>A compile past its deadline stops and fails, said; nothing is cached, and the policy that runs goes on (the feed offers nothing).</summary>
    [Fact]
    public async Task ACompilePastItsDeadlineStopsAndFails()
    {
        using var dir = new TempDir();
        using var compiler = new PolicyCompiler(shared.References, shared.Generators) { Deadline = TimeSpan.FromMilliseconds(1) };
        var generations = new CompiledGenerations(compiler, new CompileCache(dir.Sub("cache")),
            CompileIdentity.Of(compiler, shared.References, shared.Generators));
        var source = Samples.Source(dir, "Simulations/Loop4096");
        var build = await generations.BuildAsync(source);
        Assert.Null(build.Image);
        Assert.Matches(@"^error: compiling the policy took longer than 0\.001 s and was stopped$", Assert.Single(build.Diagnostics));
        Assert.Null(generations.Cached(source));
        var markers = PolicyMarkers.Open(dir.Sub("state"));
        var offered = new List<PolicyImage>();
        var log = new StringWriter();
        await new GenerationFeed(generations, markers, source.Directory, log, "koke-policy-test").RunAsync(offered.Add, CancellationToken.None);
        Assert.Empty(offered);
        Assert.Contains("does not compile; the one that runs goes on", log.ToString());
    }

    /// <summary>The session's own cancellation (its end) is no deadline: it cancels the compile as before.</summary>
    [Fact]
    public async Task TheCallersCancellationStillCancels()
    {
        using var dir = new TempDir();
        using var cancelled = new CancellationTokenSource();
        cancelled.Cancel();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => shared.Compiler.CompileAsync(Samples.Source(dir, "Simulations/Loop4096"), cancelled.Token));
    }

    /// <summary>
    /// CX3-10: simulations whose names differ only where the generated names put '_' (A_B and
    /// A.B; A.B_C and A_B.C) compile together, each with its own generated class and programs.
    /// </summary>
    [Theory]
    [InlineData("A_B", "A", "B")]
    [InlineData("A.B_C", "A_B", "C")]
    public async Task SimulationsWhoseNamesFoldAlikeEachRegister(string first, string ns, string name)
    {
        var dot = first.LastIndexOf('.');
        string Declared(string space, string type) => space.Length == 0
            ? $"public sealed class {type} : Mover {{ }}\n"
            : $"namespace {space}\n{{\n    public sealed class {type} : Mover {{ }}\n}}\n";
        var source = """
            using Koke.Policy.Sdk.Simulations;

            public struct Box { public double X; }

            public abstract class Mover : WindowSimulation<Box>
            {
                protected override void Step(ref Box b, in SimulationInput i) => b.X += i.Dt;
            }

            """ + Declared(dot < 0 ? "" : first[..dot], first[(dot + 1)..]) + Declared(ns, name);
        var translated = await Translated.CompileAsync(shared, source);
        foreach (var type in (string[])[first, $"{ns}.{name}"])
            Assert.Equal(["X"], translated.Of(type).Programs.SlotNames);
    }
}
