// SPDX-License-Identifier: GPL-3.0-or-later
using System.Collections.Concurrent;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Text;
using Koke.Policy.Host;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.Emit;

namespace Koke.Policy.Compiler;

/// <summary>A source compiled: the assembly (its PDB in it) when it compiled, and the diagnostics.</summary>
sealed record CompileResult(byte[]? Assembly, IReadOnlyList<string> Diagnostics);

/// <summary>
/// Compiles policy sources with Roslyn on a thread of its own, at the lowest priority, one
/// source at a time and without a concurrent build (m3-plan 3.29: the thread pool stays the
/// session's; X4 measured no delay of the session's answers from it). A source is compiled as a
/// library with the SDK's implicit usings (as an IDE project of it has them), nullable on,
/// optimized and deterministic, its PDB embedded so that a stack trace names its lines, after
/// the source generators ran on it (the translator, m7-plan 4.3: its KOKE7xxx refusals fail the
/// compile). A compile that takes longer than <see cref="Deadline"/> is stopped, and fails with
/// that said; the policy that runs goes on. Diagnostics are lines of
/// <c>path(line,col): error CSxxxx: message</c>, in English.
/// </summary>
sealed class PolicyCompiler : IDisposable
{
    /// <summary>The name of the compiler's thread.</summary>
    public const string ThreadName = "koke-policy-compiler";

    const int PRIO_PROCESS = 0, Lowest = 19;

    // The usings the SDK's ImplicitUsings gives a project (Microsoft.NET.Sdk).
    const string ImplicitUsings = """
        global using global::System;
        global using global::System.Collections.Generic;
        global using global::System.IO;
        global using global::System.Linq;
        global using global::System.Net.Http;
        global using global::System.Threading;
        global using global::System.Threading.Tasks;
        """;

    [DllImport("libc")]
    static extern int setpriority(int which, int who, int prio);

    [DllImport("libc")]
    static extern int gettid();

    /// <summary>
    /// How long a compile may take before it is stopped, by default (m7-plan 4.3, J-5558): at
    /// least 3 times the slowest correct compile measured (docs/research/evidence/m7-s2/).
    /// </summary>
    public static readonly TimeSpan DefaultDeadline = TimeSpan.FromSeconds(10);

    readonly ReferenceSet _references;
    readonly GeneratorSet _generators;
    readonly BlockingCollection<Action> _work = [];
    readonly Thread _thread;
    readonly SyntaxTree _usings;
    int _compiles;

    public PolicyCompiler(ReferenceSet references, GeneratorSet generators)
    {
        _references = references;
        _generators = generators;
        _usings = CSharpSyntaxTree.ParseText(ImplicitUsings, ParseOptions, path: "GlobalUsings.g.cs", encoding: Encoding.UTF8);
        _thread = new Thread(Run) { Name = ThreadName, IsBackground = true };
        _thread.Start();
    }

    /// <summary>How sources are parsed: the compiler's default language version, no symbols defined.</summary>
    public CSharpParseOptions ParseOptions { get; } = new(LanguageVersion.Default);

    /// <summary>How sources are compiled.</summary>
    public CSharpCompilationOptions Options { get; } = new(
        OutputKind.DynamicallyLinkedLibrary,
        optimizationLevel: OptimizationLevel.Release,
        nullableContextOptions: NullableContextOptions.Enable,
        deterministic: true,
        concurrentBuild: false);

    /// <summary>The language version sources are compiled in (for the cache's key).</summary>
    public string Language => ParseOptions.LanguageVersion.MapSpecifiedToEffectiveVersion().ToDisplayString();

    /// <summary>The symbols defined (for the cache's key).</summary>
    public string Defines => string.Join(';', ParseOptions.PreprocessorSymbolNames);

    /// <summary>How long a compile may take before it is stopped.</summary>
    public TimeSpan Deadline { get; init; } = DefaultDeadline;

    /// <summary>How many sources it compiled.</summary>
    public int Compiles => Volatile.Read(ref _compiles);

    /// <summary>The thread the last compilation ran on (for the tests).</summary>
    internal string? LastThread { get; private set; }

    /// <summary>Compiles <paramref name="source"/> on the compiler's thread.</summary>
    public Task<CompileResult> CompileAsync(SourceSet source, CancellationToken ct = default)
    {
        var done = new TaskCompletionSource<CompileResult>(TaskCreationOptions.RunContinuationsAsynchronously);
        _work.Add(() =>
        {
            try
            {
                done.SetResult(Compile(source, ct));
            }
            catch (Exception e)
            {
                done.SetException(e);
            }
        }, ct);
        return done.Task;
    }

    public void Dispose() => _work.CompleteAdding();

    void Run()
    {
        // Linux has no thread priorities but niceness per thread: a thread's id is a process id.
        _ = setpriority(PRIO_PROCESS, gettid(), Lowest);
        foreach (var work in _work.GetConsumingEnumerable()) work();
    }

    CompileResult Compile(SourceSet source, CancellationToken ct)
    {
        LastThread = Thread.CurrentThread.Name;
        Interlocked.Increment(ref _compiles);
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(ct);
        deadline.CancelAfter(Deadline);
        try
        {
            return CompileWithin(source, deadline.Token);
        }
        catch (OperationCanceledException) when (!ct.IsCancellationRequested && deadline.IsCancellationRequested)
        {
            return new CompileResult(null, [$"error: compiling the policy took longer than {Deadline.TotalSeconds:0.###} s and was stopped"]);
        }
    }

    CompileResult CompileWithin(SourceSet source, CancellationToken ct)
    {
        var trees = source.Files
            .Select(file => CSharpSyntaxTree.ParseText(file.Text, ParseOptions, source.PathOf(file), Encoding.UTF8, ct))
            .Append(_usings);
        var compilation = CSharpCompilation.Create($"koke-policy-{source.Hash[..16]}", trees, _references.References, Options);
        GeneratorDriver driver = CSharpGeneratorDriver.Create(_generators.Generators, parseOptions: ParseOptions);
        driver = driver.RunGeneratorsAndUpdateCompilation(compilation, out var generated, out var generatorDiagnostics, ct);
        var run = driver.GetRunResult();
        bool generatorFailed = run.Results.Any(r => r.Exception is not null);
        using var image = new MemoryStream();
        var emitted = generated.Emit(image, options: new EmitOptions(debugInformationFormat: DebugInformationFormat.Embedded), cancellationToken: ct);
        bool IsError(Diagnostic d) => d.Severity == DiagnosticSeverity.Error || (generatorFailed && d.Id is "CS8784" or "CS8785");
        var diagnostics = generatorDiagnostics.Concat(emitted.Diagnostics)
            .Where(d => d.Severity >= DiagnosticSeverity.Warning && !d.IsSuppressed)
            .OrderBy(d => IsError(d) ? 0 : 1)
            .Select(d => Format(d, IsError(d)))
            .ToList();
        bool success = emitted.Success && !generatorFailed && !generatorDiagnostics.Any(d => d.Severity == DiagnosticSeverity.Error);
        return new CompileResult(success ? image.ToArray() : null, diagnostics);
    }

    // `path(line,col): error CSxxxx: message`, as compilers and editors print them.
    // A generator that threw (CS8784, CS8785: warnings of Roslyn's) fails the compile, so it says error.
    static string Format(Diagnostic diagnostic, bool asError)
    {
        string severity = asError ? "error" : "warning";
        string message = diagnostic.GetMessage(CultureInfo.InvariantCulture);
        if (!diagnostic.Location.IsInSource) return $"{severity} {diagnostic.Id}: {message}";
        var span = diagnostic.Location.GetMappedLineSpan();
        return $"{span.Path}({span.StartLinePosition.Line + 1},{span.StartLinePosition.Character + 1}): {severity} {diagnostic.Id}: {message}";
    }
}
