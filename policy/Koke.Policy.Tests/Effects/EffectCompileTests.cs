// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.RegularExpressions;
using Koke.Policy.Host;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// What cannot be captured symbolically does not compile (m7-plan 4.2; P0-4's refusals): a
/// symbolic value never converts to a C# one, and a symbolic truth has no <c>true</c> operator,
/// so a branch, a loop or a library call on one is an error at its line in the host's compiler.
/// </summary>
public class EffectCompileTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    const string Source = """
        using System;
        using Koke.Policy.Sdk.Effects;

        sealed class Branching : WindowEffect
        {
            public Branching() : base(EffectKinds.Open) { }

            protected override EffectSpec Build(EffectContext e)
            {
                BODY
                return new EffectSpec();
            }
        }
        """;

    public static TheoryData<string, string> Refusals() => new()
    {
        { "if (e.Time > 0.5) { }", "CS0029" },
        { "double d = e.Time;", "CS0029" },
        { "var d = (double)e.Time;", "CS0030" },
        { "var s = Math.Sin(e.Time);", "CS1503" },
        { "var both = e.Time > 0.0 && e.Time < 1.0;", "CS0218" },
        { "var v = e.Showing ? 1.0 : 0.0;", "CS0029" },
        { "while (e.Time < 1.0) { }", "CS0029" },
        { "for (int i = 0; e.Time > i; i++) { }", "CS0029" },
        { "int n = (int)e.Time;", "CS0030" },
        { "bool shown = e.Showing;", "CS0029" },
    };

    [Theory]
    [MemberData(nameof(Refusals))]
    public async Task ABranchOrALibraryCallOnASymbolicValueDoesNotCompile(string body, string error)
    {
        using var dir = new TempDir();
        var path = dir.Sub("source");
        Directory.CreateDirectory(path);
        File.WriteAllText(Path.Combine(path, "Branching.cs"), Source.Replace("BODY", body, StringComparison.Ordinal));
        var result = await shared.Compiler.CompileAsync(SourceSet.Read(path));
        Assert.Null(result.Assembly);
        var errors = result.Diagnostics.Where(d => d.Contains(": error ", StringComparison.Ordinal)).ToList();
        Assert.NotEmpty(errors);
        Assert.All(errors, d => Assert.Matches($@"Branching\.cs\(10,\d+\): error {error}: ", d));
    }

    [Fact]
    public async Task TheSymbolicFormOfTheSameCompiles()
    {
        using var dir = new TempDir();
        var path = dir.Sub("source");
        Directory.CreateDirectory(path);
        File.WriteAllText(Path.Combine(path, "Branching.cs"), Source.Replace(
            "BODY",
            "var v = Sym.Select((e.Time > 0.0) & (e.Time < 1.0), Sym.Sin(e.Time), Sym.Max(e.Time, 1.0)); bool known = e.HasTarget;",
            StringComparison.Ordinal));
        var result = await shared.Compiler.CompileAsync(SourceSet.Read(path));
        Assert.DoesNotContain(result.Diagnostics, d => Regex.IsMatch(d, ": error "));
    }
}
