// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using System.Globalization;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// The translator's structural budget (m7-plan 4.3, J-5444, J-5558): P0-1's hostile samples (two
/// and three nested loops of 4,000, an inlining fan of depth 26, 64 × 1,024 iterations with a
/// local and a run-time if) are each refused with a KOKE7xxx before the compile's memory reaches
/// 2 GiB. Each compiles in a child of its own (<see cref="Child"/>) bounded to 2 GiB of heap and
/// 60 s, so that a budget that fails is a child that runs out, recorded as the test's failure,
/// and never this test host grown without bound.
/// </summary>
public class TranslatorHostileTests
{
    const long TwoGiB = 2L << 30;

    [Theory]
    [InlineData("NestedLoops2", "KOKE7014")]
    [InlineData("NestedLoops3", "KOKE7014")]
    [InlineData("FanOut", "KOKE7014")]
    [InlineData("ForkQuadratic", "KOKE7014")]
    public void AHostileSampleIsRefusedWellBelowTwoGiB(string name, string code)
    {
        var file = Path.Combine(AppContext.BaseDirectory, "Samples", "Simulations", "Hostile", name + ".cs");
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(60), "translate", file);
        Assert.True(run.Exit == 0, $"the bounded compile of {name} ended with {run.Exit} (-1: its 60 s ran out; an OutOfMemoryException: its 2 GiB heap):\n{run.Output}");
        Assert.Contains($"error {code}: ", run.Output);
        long peak = long.Parse(run.Value("peak-kib"), CultureInfo.InvariantCulture) * 1024;
        Assert.True(peak < TwoGiB / 4, $"the compile of {name} peaked at {peak >> 20} MiB");
    }

    /// <summary>
    /// Shapes past the per-entry budget (the bound verifier's, J-5786–J-5788), written here because
    /// they are large: a struct nested 6,000 deep (the layouts' recursion), 100 nested structs over
    /// a 4,096-lane inline array with long field names (the lanes' names: as the state, refused for
    /// its slots; as a local, a correct entry), and 60 simulations of 8 entries each near the raw
    /// cap (the compilation's total). Each is refused with a KOKE7014 or compiles, in the bounded
    /// child, well below 2 GiB.
    /// </summary>
    [Theory]
    [InlineData("DeepStruct", true)]
    [InlineData("DeepNamesState", true)]
    [InlineData("DeepNamesLocal", false)]
    [InlineData("ManyTypes", true)]
    public void AWrittenHostileSourceIsDecidedWellBelowTwoGiB(string name, bool refused)
    {
        using var dir = new TempDir();
        var file = dir.Sub(name + ".cs");
        File.WriteAllText(file, Written(name));
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(60), "translate", file);
        Assert.True(run.Exit == 0, $"the bounded compile of {name} ended with {run.Exit} (-1: its 60 s ran out; 134: a stack overflow or an abort):\n{Head(run.Output)}");
        if (refused) Assert.Contains("error KOKE7014: ", run.Output);
        Assert.True(run.Output.Contains(refused ? "compiled no" : "compiled yes"), Head(run.Output));
        long peak = long.Parse(run.Value("peak-kib"), CultureInfo.InvariantCulture) * 1024;
        Assert.True(peak < TwoGiB / 4, $"the compile of {name} peaked at {peak >> 20} MiB");
    }

    /// <summary>
    /// CX9-1: field chains walked as places, (a) 5,000 class fields read on their own and (b)
    /// 2,000 at the bottom of a left-deep sum of 1,400 terms (Roslyn binds a sum iteratively; the
    /// sum takes the translator's evaluation near its stack guard, and the chain starts there:
    /// either alone fits the compiler thread's stack). Each is refused, by the translator's
    /// KOKE7014 or by Roslyn, in the bounded child, and never overflows its stack (exit 134).
    /// (About 7,700 chained fields overflow Roslyn's own binder on the compiler thread, before
    /// the translator runs: a crash of the launcher that its supervision puts aside, H4.)
    /// </summary>
    [Theory]
    [InlineData("FieldChain")]
    [InlineData("SumOverFieldChain")]
    public void AFieldChainIsRefusedWithoutOverflowingTheStack(string name)
    {
        using var dir = new TempDir();
        var file = dir.Sub(name + ".cs");
        File.WriteAllText(file, Written(name));
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(60), "translate", file);
        Assert.True(run.Exit == 0, $"the bounded compile of {name} ended with {run.Exit} (-1: its 60 s ran out; 134: a stack overflow or an abort):\n{Head(run.Output)}");
        Assert.Matches(@"error (KOKE7014|CS\d+): ", run.Output);
        Assert.Contains("compiled no", run.Output);
        long peak = long.Parse(run.Value("peak-kib"), CultureInfo.InvariantCulture) * 1024;
        Assert.True(peak < TwoGiB / 4, $"the compile of {name} peaked at {peak >> 20} MiB");
    }

    /// <summary>
    /// CX3-1: a state of zero-lane structs shared as a binary DAG (2^60 paths), and an inline array
    /// of int.MaxValue zero-lane elements, are each decided (refused or translated) well within the
    /// host's 10 s deadline, in the bounded child; and the compiler thread is free after it: the
    /// next compile on it builds.
    /// </summary>
    [Theory]
    [InlineData("EmptyDag")]
    [InlineData("EmptyInlineArray")]
    public void AShapeOfNoLanesIsDecidedInTimeAndTheNextCompileBuilds(string name)
    {
        var file = Path.Combine(AppContext.BaseDirectory, "Samples", "Simulations", "Hostile", name + ".cs");
        var next = Path.Combine(AppContext.BaseDirectory, "Samples", "Simulations", "Jelly4.cs");
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(60), "then", file, next);
        Assert.True(run.Exit == 0, $"the bounded compile of {name} ended with {run.Exit} (-1: its 60 s ran out):\n{Head(run.Output)}");
        double ms = double.Parse(run.Value("elapsed-ms"), CultureInfo.InvariantCulture);
        Assert.True(ms < 10_000, $"the compile of {name} took {ms} ms:\n{Head(run.Output)}");
        Assert.Equal("yes", run.Value("then-compiled"));
        // Decided by the lane-skip (a type of no lane is not walked), never by the walk budget (T3-6).
        Assert.DoesNotContain("types laid out or named", run.Output);
        long peak = long.Parse(run.Value("peak-kib"), CultureInfo.InvariantCulture) * 1024;
        Assert.True(peak < TwoGiB / 4, $"the compile of {name} peaked at {peak >> 20} MiB");
    }

    /// <summary>
    /// T3-6: CX3-1's walk budget reached (<c>Budget.TypeVisits</c>): a state of 1,024 lanes (an
    /// inline array, the most a state's slots take), each nested 71 single-field structs deep, is
    /// named lane by lane through its whole nesting (about 73,000 types named) and refused with a
    /// KOKE7014 that names the budget, in the bounded child, well below 2 GiB.
    /// </summary>
    [Fact]
    public void ALaneWalkPastTheTypeBudgetIsRefused()
    {
        using var dir = new TempDir();
        var file = dir.Sub("NamesWalk.cs");
        File.WriteAllText(file, Written("NamesWalk"));
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(60), "translate", file);
        Assert.True(run.Exit == 0, $"the bounded compile ended with {run.Exit}:\n{Head(run.Output)}");
        Assert.Contains("error KOKE7014: ", run.Output);
        Assert.Contains("types laid out or named", run.Output);
        Assert.Contains("compiled no", run.Output);
        long peak = long.Parse(run.Value("peak-kib"), CultureInfo.InvariantCulture) * 1024;
        Assert.True(peak < TwoGiB / 4, $"the compile peaked at {peak >> 20} MiB");
    }

    static string Head(string output) => output.Length <= 4000 ? output : output[..4000];

    static string Written(string name)
    {
        var s = new System.Text.StringBuilder("using System.Runtime.CompilerServices;\nusing Koke.Policy.Sdk.Simulations;\nnamespace Hostile;\npublic struct S { public double A; }\n");
        switch (name)
        {
            case "DeepStruct":
                s.Append("public struct U0 { public double A; }\n");
                for (int k = 1; k <= 6000; k++) s.Append($"public struct U{k} {{ public U{k - 1} a; }}\n");
                s.Append("public sealed class DeepStruct : WindowSimulation<S>\n{\n    protected override void Step(ref S s, in SimulationInput i) { U6000 u = default; s.A = 1; }\n}\n");
                break;
            case "DeepNamesState":
            case "DeepNamesLocal":
                var field = "f" + new string('x', 126);
                s.Append("[InlineArray(4096)] public struct T0 { double _e; }\n");
                for (int k = 1; k <= 100; k++) s.Append($"public struct T{k} {{ public T{k - 1} {field}; }}\n");
                s.Append(name == "DeepNamesState"
                    ? "public sealed class DeepNames : WindowSimulation<T100>\n{\n    protected override void Step(ref T100 s, in SimulationInput i) { }\n}\n"
                    : "public sealed class DeepNames : WindowSimulation<S>\n{\n    protected override void Step(ref S s, in SimulationInput i) { T100 t = default; t = t; s.A = 1; }\n}\n");
                break;
            case "NamesWalk":
                s.Append("public struct W0 { public double A; }\n");
                for (int k = 1; k <= 70; k++) s.Append($"public struct W{k} {{ public W{k - 1} a; }}\n");
                s.Append("[InlineArray(1024)] public struct L { W70 _e; }\n");
                s.Append("public sealed class NamesWalk : WindowSimulation<L>\n{\n    protected override void Step(ref L s, in SimulationInput i) { }\n}\n");
                break;
            case "ManyTypes":
                var body = "for (int k = 0; k < 4096; k++) { " + string.Concat(Enumerable.Repeat("x = x * i.Dt + i.Scale; ", 24)) + "} s.A = x;";
                s.Append("public abstract class Heavy : WindowSimulation<S>\n{\n");
                foreach (var entry in (string[])["Init", "Step", "Grab", "Release", "Drag", "Resize", "Scale", "Jump"])
                    s.Append($"    protected override void {entry}(ref S s, in SimulationInput i) {{ double x = s.A; {body} }}\n");
                s.Append("}\n");
                for (int n = 0; n < 60; n++) s.Append($"public sealed class Many{n} : Heavy {{ }}\n");
                break;
            case "FieldChain":
            case "SumOverFieldChain":
                bool sum = name == "SumOverFieldChain";
                var chain = "R" + string.Concat(Enumerable.Repeat(".n", sum ? 2000 : 5000)) + ".A";
                var value = sum ? chain + string.Concat(Enumerable.Repeat(" + 1.0", 1400)) : chain;
                s.Append("public sealed class N { public N n = null!; public double A; }\n");
                s.Append($"public sealed class {name} : WindowSimulation<S>\n{{\n    static readonly N R = new();\n");
                s.Append($"    protected override void Step(ref S s, in SimulationInput i) {{ s.A = {value}; }}\n}}\n");
                break;
        }
        return s.ToString();
    }
}

/// <summary>
/// A child of the tests' own assembly (<see cref="Program"/>), bounded as kokeWM bounds its policy
/// host: its GC heap by <c>DOTNET_GCHeapHardLimit</c> and its time by a kill. (The gates reach no
/// systemd user manager, so the cgroup of scripts/capped.sh is the whole run's: S2 ran this class
/// alone under <c>capped.sh --mem 2G --timeout 60</c> too.)
/// </summary>
static class Child
{
    public sealed record Result(int Exit, string Output)
    {
        public string Value(string key) =>
            Output.Split('\n').Select(l => l.Trim()).First(l => l.StartsWith(key + " ", StringComparison.Ordinal))[(key.Length + 1)..];
    }

    /// <summary>Runs <c>dotnet Koke.Policy.Tests.dll ARGS</c> with a GC heap of <paramref name="heap"/> bytes for at most <paramref name="limit"/>; a child it kills ends with -1.</summary>
    public static Result Run(long heap, TimeSpan limit, params string[] args)
    {
        var start = new ProcessStartInfo("dotnet")
        {
            RedirectStandardOutput = true,
            RedirectStandardError = true,
        };
        start.Environment["DOTNET_GCHeapHardLimit"] = "0x" + heap.ToString("x", CultureInfo.InvariantCulture);
        start.Environment["DOTNET_EnableDiagnostics"] = "0";
        foreach (var a in (string[])[typeof(Program).Assembly.Location, .. args]) start.ArgumentList.Add(a);
        using var child = Process.Start(start)!;
        var stdout = child.StandardOutput.ReadToEndAsync();
        var stderr = child.StandardError.ReadToEndAsync();
        if (!child.WaitForExit(limit))
        {
            child.Kill(entireProcessTree: true);
            child.WaitForExit();
            return new Result(-1, stdout.Result + stderr.Result);
        }
        child.WaitForExit();
        return new Result(child.ExitCode, stdout.Result + stderr.Result);
    }
}
