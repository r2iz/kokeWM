// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.RegularExpressions;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// The translator's refusals (m7-plan 4.3, J-5436; P0-1's 14 samples and the white list's other
/// codes): each sample, compiled alone as the host compiles it, fails with exactly one error, the
/// KOKE code its marked line expects, at that line.
/// </summary>
public class TranslatorRefusalTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    static string Dir => Path.Combine(AppContext.BaseDirectory, "Samples", "Simulations", "Refusals");

    static List<string> Files() => [.. Directory.EnumerateFiles(Dir, "*.cs").Select(f => Path.GetFileNameWithoutExtension(f)).Order()];

    public static TheoryData<string> Names() => [.. Files()];

    /// <summary>P0-1's 14 are all there.</summary>
    [Fact]
    public void P0OnesFourteenAreThere()
    {
        string[] fourteen = ["Recursion", "While", "ForByState", "NewArray", "TryThrow", "VirtualCall", "StaticField", "String", "Linq", "SdkCall", "Checked", "RefEscape", "DynamicIndex", "HugeLoop"];
        Assert.Empty(fourteen.Except(Files()));
    }

    [Theory]
    [MemberData(nameof(Names))]
    public async Task EachSampleIsRefusedAtItsMarkedLine(string name)
    {
        var text = File.ReadAllText(Path.Combine(Dir, name + ".cs"));
        var lines = text.Split('\n');
        int marked = Array.FindIndex(lines, l => l.Contains("// expect KOKE"));
        string code = Regex.Match(lines[marked], @"expect (KOKE\d{4})").Groups[1].Value;
        var (image, diagnostics) = await Translated.DiagnosticsAsync(shared, text);
        Assert.Null(image);
        var error = Assert.Single(diagnostics, d => d.Contains(": error "));
        Assert.Matches($@"/Policy\.cs\({marked + 1},\d+\): error {code}: ", error);
    }

    /// <summary>
    /// .NET's hypot, double's or float's, is refused (KOKE7018), and the error names the SDK's
    /// SimulationMath.Hypot: .NET's value depends on the .NET it runs on, so kokeWM's could not be
    /// promised to be the same bits.
    /// </summary>
    [Theory]
    [InlineData("double.Hypot(s.A, s.B)")]
    [InlineData("float.Hypot((float)s.A, (float)s.B)")]
    [InlineData("System.Double.Hypot(y: s.B, x: s.A)")]
    public async Task DotNetsHypotIsRefusedForTheSdksOwn(string call)
    {
        var text = $$"""
            using Koke.Policy.Sdk.Simulations;

            namespace Refusals;

            public struct S
            {
                public double A, B, L;
            }

            public sealed class Hypot : WindowSimulation<S>
            {
                protected override void Step(ref S s, in SimulationInput i)
                {
                    s.L = {{call}};
                }
            }
            """;
        var (image, diagnostics) = await Translated.DiagnosticsAsync(shared, text);
        Assert.Null(image);
        var error = Assert.Single(diagnostics, d => d.Contains(": error "));
        Assert.Matches(@"/Policy\.cs\(14,\d+\): error KOKE7018: ", error);
        Assert.Contains("SimulationMath.Hypot", error);
    }

    // One simulation over a state of doubles A, B and L, with `members` beside its step `body`;
    // the line of `body` is 16, of `members` 18 and of the simulation 12.
    static string Simulation(string body, string members = "", string types = "") => $$"""
        using System;
        using System.Runtime.InteropServices;
        using Koke.Policy.Sdk.Simulations;

        namespace Refusals;

        public struct S
        {
            public double A, B, L;
        }

        public sealed class Shape : WindowSimulation<S>
        {
            protected override void Step(ref S s, in SimulationInput i)
            {
                {{body}}
            }
            {{members}}
        }

        {{types}}
        """;

    static async Task AssertRefused(CompilerFixture shared, string text, string code, int line)
    {
        var (image, diagnostics) = await Translated.DiagnosticsAsync(shared, text);
        Assert.Null(image);
        var error = Assert.Single(diagnostics, d => d.Contains(": error "));
        Assert.Matches($@"/Policy\.cs\({line},\d+\): error {code}: ", error);
    }

    static async Task AssertCompiles(CompilerFixture shared, string text)
    {
        var (image, diagnostics) = await Translated.DiagnosticsAsync(shared, text);
        Assert.True(image is not null, string.Join("\n", diagnostics));
    }

    /// <summary>
    /// CX3-2: Math.Clamp throws in C# when its low bound is above its high one, so it is taken only
    /// with both bounds constant (after the translator's folding) and in order; any other is
    /// KOKE7005, and the error names SimulationMath.Clamp, which never throws.
    /// </summary>
    [Theory]
    [InlineData("s.L = Math.Clamp(s.A, s.B, 1.0);")]
    [InlineData("s.L = Math.Clamp(s.A, 0.0, s.B);")]
    [InlineData("s.L = Math.Clamp(s.A, 2.0, 1.0);")]
    [InlineData("double lo = 3, hi = 1; s.L = Math.Clamp(s.A, lo, hi);")]
    // Bounds whose order KIR1's flush hides (both 0 once flushed): C# compares them unflushed and throws.
    [InlineData("s.L = Math.Clamp(s.A, double.Epsilon, 0.0);")]
    [InlineData("s.L = Math.Clamp(s.A, 0.0, -double.Epsilon);")]
    [InlineData("double lo = 1e-308 / 10; s.L = Math.Clamp(s.A, lo, 0.0);")]
    public async Task MathClampIsRefusedUnlessItsBoundsAreConstantsInOrder(string body)
    {
        var (image, diagnostics) = await Translated.DiagnosticsAsync(shared, Simulation(body));
        Assert.Null(image);
        var error = Assert.Single(diagnostics, d => d.Contains(": error "));
        Assert.Matches(@"/Policy\.cs\(16,\d+\): error KOKE7005: ", error);
        Assert.Contains("SimulationMath.Clamp", error);
    }

    [Theory]
    [InlineData("s.L = Math.Clamp(s.A, 0.0, 1.0);")]
    [InlineData("s.L = Math.Clamp(s.A, 1, 1);")]
    [InlineData("double lo = -1, hi = 1; s.L = Math.Clamp(s.A, lo, hi);")]
    [InlineData("s.L = Math.Clamp(s.A, -0.0, 0.0);")]
    [InlineData("s.L = Math.Clamp(s.A, 0.0, -0.0);")]
    [InlineData("s.L = Math.Clamp(s.A, -double.Epsilon, double.Epsilon);")]
    [InlineData("s.L = SimulationMath.Clamp(s.A, s.B, 1.0);")]
    [InlineData("s.L = SimulationMath.Clamp(s.A, 2.0, 1.0);")]
    public async Task AClampThatCannotThrowIsTaken(string body) => await AssertCompiles(shared, Simulation(body));

    /// <summary>
    /// CX3-3: Config reads kokeWM's value for the entry's own input only: on another receiver (the
    /// default input, whose Config throws in C#; a copy) it is KOKE7099. An inlined method's in
    /// parameter that is the entry's input reads it as the entry does.
    /// </summary>
    [Theory]
    [InlineData("s.A = default(SimulationInput).Config(\"effects.k\");")]
    [InlineData("var j = i; s.A = j.Config(\"effects.k\");")]
    [InlineData("s.A = Copy(i);", "static double Copy(SimulationInput j) => j.Config(\"effects.k\");", 18)]
    public async Task ConfigOnAnotherInputIsRefused(string body, string members = "", int line = 16) =>
        await AssertRefused(shared, Simulation(body, members), "KOKE7099", line);

    [Fact]
    public async Task ConfigThroughAnInParameterOfTheEntrysInputIsTaken() =>
        await AssertCompiles(shared, Simulation("s.A = Read(in i);", "static double Read(in SimulationInput j) => j.Config(\"effects.k\");"));

    /// <summary>CX3-4: a struct of explicit layout (overlapping fields) is KOKE7013 as a local and as an inlined method's parameter too.</summary>
    [Theory]
    [InlineData("Overlap p = default; p.A = 1; p.B = 2; s.A = p.A;", "", 16)]
    [InlineData("s.A = First(default);", "static double First(Overlap p) => p.A;", 16)]
    public async Task AStructOfExplicitLayoutIsRefused(string body, string members, int line) =>
        await AssertRefused(shared, Simulation(body, members, """
            [StructLayout(LayoutKind.Explicit)]
            public struct Overlap
            {
                [FieldOffset(0)] public double A;
                [FieldOffset(0)] public double B;
            }
            """), "KOKE7013", line);

    /// <summary>
    /// CX3-6: an explicit static constructor runs before the first call into its type (and may
    /// throw TypeInitializationException): a struct's method of such a type is KOKE7007, and so
    /// is a simulation that has one.
    /// </summary>
    [Fact]
    public async Task AStructWithAStaticConstructorIsRefused() =>
        await AssertRefused(shared, Simulation("Counter c = default; s.A = c.Get();", "", """
            public struct Counter
            {
                static Counter() { }

                public double Get() => 1;
            }
            """), "KOKE7007", 16);

    [Fact]
    public async Task ASimulationWithAStaticConstructorIsRefused() =>
        await AssertRefused(shared, Simulation("s.A = 1;", "static Shape() { }"), "KOKE7007", 12);
}
