using System.Collections.Immutable;
using System.Text;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.Emit;
using Microsoft.CodeAnalysis.Text;

namespace X4;

static class RefSources
{
    public static string RuntimeDir => Path.GetDirectoryName(typeof(object).Assembly.Location)!;

    // dotnet/shared/Microsoft.NETCore.App/<ver> -> dotnet/packs/Microsoft.NETCore.App.Ref/<ver>/ref/net10.0
    public static string PackDir
    {
        get
        {
            var version = Path.GetFileName(RuntimeDir);
            var root = Path.GetFullPath(Path.Combine(RuntimeDir, "..", "..", ".."));
            return Path.Combine(root, "packs", "Microsoft.NETCore.App.Ref", version, "ref", "net10.0");
        }
    }

    static readonly string[] PolicyDlls = ["Koke.Policy.Sdk.dll", "Koke.Policy.Wire.dll", "Google.Protobuf.dll"];

    static IEnumerable<string> Policy() => PolicyDlls.Select(n => Path.Combine(AppContext.BaseDirectory, n));

    public static string[] Pack() => [.. Directory.GetFiles(PackDir, "*.dll").Order(StringComparer.Ordinal), .. Policy()];

    // The running runtime's own assemblies (TRUSTED_PLATFORM_ASSEMBLIES under the shared framework).
    public static string[] Tpa()
    {
        var tpa = ((string)AppContext.GetData("TRUSTED_PLATFORM_ASSEMBLIES")!).Split(Path.PathSeparator);
        return [.. tpa.Where(p => Path.GetDirectoryName(p) == RuntimeDir).Order(StringComparer.Ordinal), .. Policy()];
    }

    public static string[] Get(string name) => name switch
    {
        "pack" => Pack(),
        "tpa" => Tpa(),
        _ => throw new ArgumentException($"unknown reference source {name}"),
    };
}

sealed record CompileResult(
    bool Success, byte[]? Image, int Errors, int Warnings, string[] Diagnostics,
    double ParseMs, double CreateMs, double EmitMs)
{
    public double TotalMs => ParseMs + CreateMs + EmitMs;
}

/// <summary>Compiles one policy source file in memory against fixed references.</summary>
sealed class PolicyCompiler
{
    // What the SDK's ImplicitUsings gives a console project.
    const string GlobalUsingsText = """
        global using global::System;
        global using global::System.Collections.Generic;
        global using global::System.IO;
        global using global::System.Linq;
        global using global::System.Net.Http;
        global using global::System.Threading;
        global using global::System.Threading.Tasks;
        """;

    readonly ImmutableArray<MetadataReference> _refs;
    readonly CSharpParseOptions _parse = new(LanguageVersion.Default);
    readonly CSharpCompilationOptions _options;
    readonly EmitOptions _emit = new(debugInformationFormat: DebugInformationFormat.Embedded);
    readonly SyntaxTree _globalUsings;
    CSharpCompilation? _last;
    SyntaxTree? _lastTree;

    public double RefsMs { get; }
    public int RefCount => _refs.Length;

    public PolicyCompiler(IEnumerable<string> paths, bool concurrentBuild)
    {
        var t = Clock.Now();
        _refs = [.. paths.Select(p => (MetadataReference)MetadataReference.CreateFromFile(p))];
        RefsMs = Clock.MsSince(t);
        _options = new CSharpCompilationOptions(
            OutputKind.DynamicallyLinkedLibrary,
            optimizationLevel: OptimizationLevel.Release,
            nullableContextOptions: NullableContextOptions.Enable,
            concurrentBuild: concurrentBuild,
            deterministic: true);
        _globalUsings = CSharpSyntaxTree.ParseText(SourceText.From(GlobalUsingsText, Encoding.UTF8), _parse, "GlobalUsings.g.cs");
    }

    /// <summary>
    /// Compiles <paramref name="source"/> as assembly <paramref name="name"/>; with
    /// <paramref name="incremental"/>, from the last successful compilation with its tree replaced.
    /// </summary>
    public CompileResult Compile(string source, string name, bool incremental = false)
    {
        var t0 = Clock.Now();
        var tree = CSharpSyntaxTree.ParseText(SourceText.From(source, Encoding.UTF8), _parse, "DefaultPolicy.cs");
        var t1 = Clock.Now();
        var compilation = incremental && _last is not null && _lastTree is not null
            ? _last.ReplaceSyntaxTree(_lastTree, tree).WithAssemblyName(name)
            : CSharpCompilation.Create(name, [_globalUsings, tree], _refs, _options);
        var t2 = Clock.Now();
        using var pe = new MemoryStream();
        var result = compilation.Emit(pe, options: _emit);
        var t3 = Clock.Now();
        if (result.Success)
        {
            _last = compilation;
            _lastTree = tree;
        }
        var diagnostics = result.Diagnostics.Where(d => d.Severity >= DiagnosticSeverity.Warning).ToArray();
        return new CompileResult(
            result.Success,
            result.Success ? pe.ToArray() : null,
            diagnostics.Count(d => d.Severity == DiagnosticSeverity.Error),
            diagnostics.Count(d => d.Severity == DiagnosticSeverity.Warning),
            [.. diagnostics.Take(5).Select(d => d.ToString())],
            Clock.Ms(t0, t1), Clock.Ms(t1, t2), Clock.Ms(t2, t3));
    }
}
