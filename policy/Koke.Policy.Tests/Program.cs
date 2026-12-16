// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using System.Globalization;
using Koke.Policy.Compiler;
using Koke.Policy.Host;

namespace Koke.Policy.Tests;

/// <summary>
/// The tests' own child (the test host never calls it): compiles a policy source as kokeWM's host
/// does, in a process of its own that the tests cap (<c>Simulations.Child</c>), and prints what
/// the compile said and what it took.
/// <list type="bullet">
/// <item><c>translate FILE...</c>: compiles the files once; prints the diagnostics, <c>elapsed-ms</c> and <c>peak-kib</c> (VmHWM).</item>
/// <item><c>measure N FILE...</c>: compiles them N times; prints <c>compile-ms</c> for each (the first is the process's first) and <c>peak-kib</c>.</item>
/// <item><c>deadline MS FILE NEXT</c>: compiles NEXT once to warm up, then FILE with a deadline of MS ms; prints <c>stopped-after-ms</c>, its diagnostics and <c>deadline-stopped</c> (no assembly, the deadline's message), then NEXT on the same compiler (waiting at most a minute) and prints <c>then-compiled</c>.</item>
/// <item><c>then FILE NEXT</c>: compiles FILE with the host's deadline, prints its diagnostics, <c>compiled</c> and <c>elapsed-ms</c>, then NEXT on the same compiler (waiting at most a minute) and prints <c>then-compiled</c>.</item>
/// </list>
/// </summary>
static class Program
{
    static int Main(string[] args)
    {
        if (args.Length < 2) return 2;
        if (args[0] == "then") return Then(args[1], args[2]);
        if (args[0] == "deadline") return Deadline(int.Parse(args[1], CultureInfo.InvariantCulture), args[2], args[3]);
        bool counted = args[0] == "measure";
        int times = args[0] == "measure" ? int.Parse(args[1], CultureInfo.InvariantCulture) : 1;
        var files = counted ? args[2..] : args[1..];
        using var dir = new TempDir();
        var path = dir.Sub("source");
        Directory.CreateDirectory(path);
        foreach (var file in files) File.Copy(file, Path.Combine(path, Path.GetFileName(file)));
        var source = SourceSet.Read(path);
        var references = ReferenceSet.Load(Console.Error);
        var generators = GeneratorSet.Load();
        using var compiler = new PolicyCompiler(references, generators) { Deadline = TimeSpan.FromMinutes(10) };
        for (int i = 0; i < times; i++)
        {
            var clock = Stopwatch.StartNew();
            var result = compiler.CompileAsync(source).GetAwaiter().GetResult();
            clock.Stop();
            if (i == 0)
            {
                foreach (var d in result.Diagnostics) Console.WriteLine(d);
                Console.WriteLine($"compiled {(result.Assembly is null ? "no" : "yes")}");
            }
            Console.WriteLine(FormattableString.Invariant($"{(args[0] == "measure" ? "compile-ms" : "elapsed-ms")} {clock.Elapsed.TotalMilliseconds:0.0}"));
        }
        Console.WriteLine($"peak-kib {Peak()}");
        return 0;
    }

    // CX3-1: one compile with the host's deadline, then the next one on the same compiler thread,
    // which a compile that never comes back would hold up.
    static int Then(string file, string next)
    {
        using var dir = new TempDir();
        var first = OneFile(dir, file, "first");
        var second = OneFile(dir, next, "next");
        using var compiler = new PolicyCompiler(ReferenceSet.Load(Console.Error), GeneratorSet.Load());
        var clock = Stopwatch.StartNew();
        var result = compiler.CompileAsync(first).GetAwaiter().GetResult();
        clock.Stop();
        foreach (var d in result.Diagnostics) Console.WriteLine(d);
        Console.WriteLine($"compiled {(result.Assembly is null ? "no" : "yes")}");
        Console.WriteLine(FormattableString.Invariant($"elapsed-ms {clock.Elapsed.TotalMilliseconds:0.0}"));
        var then = compiler.CompileAsync(second);
        Console.WriteLine($"then-compiled {(then.Wait(TimeSpan.FromMinutes(1)) && then.Result.Assembly is not null ? "yes" : "no")}");
        Console.WriteLine($"peak-kib {Peak()}");
        return 0;
    }

    // CX12-1: the deadline stops a compile inside the translator, and the compiler thread is free
    // after it: the next compile on the same compiler, under the same deadline, builds.
    static int Deadline(int ms, string file, string next)
    {
        using var dir = new TempDir();
        var slow = OneFile(dir, file, "first");
        var small = OneFile(dir, next, "next");
        var references = ReferenceSet.Load(Console.Error);
        var generators = GeneratorSet.Load();
        using (var warm = new PolicyCompiler(references, generators)) warm.CompileAsync(small).GetAwaiter().GetResult();
        using var bounded = new PolicyCompiler(references, generators) { Deadline = TimeSpan.FromMilliseconds(ms) };
        var clock = Stopwatch.StartNew();
        var stopped = bounded.CompileAsync(slow).GetAwaiter().GetResult();
        Console.WriteLine(FormattableString.Invariant($"stopped-after-ms {clock.Elapsed.TotalMilliseconds:0.0}"));
        foreach (var d in stopped.Diagnostics) Console.WriteLine(d);
        bool byDeadline = stopped.Assembly is null && stopped.Diagnostics.Any(d => d.Contains("took longer than", StringComparison.Ordinal));
        Console.WriteLine($"deadline-stopped {(byDeadline ? "yes" : "no")}");
        var then = bounded.CompileAsync(small);
        bool built = then.Wait(TimeSpan.FromMinutes(1)) && then.Result.Assembly is not null;
        if (then.IsCompletedSuccessfully && !built)
        {
            foreach (var d in then.Result.Diagnostics) Console.WriteLine(d);
        }
        Console.WriteLine($"then-compiled {(built ? "yes" : "no")}");
        Console.WriteLine($"peak-kib {Peak()}");
        return 0;
    }

    /// <summary>A source set of the one file <paramref name="from"/>, copied into <paramref name="dir"/>'s <paramref name="name"/>.</summary>
    static SourceSet OneFile(TempDir dir, string from, string name)
    {
        var path = dir.Sub(name);
        Directory.CreateDirectory(path);
        File.Copy(from, Path.Combine(path, Path.GetFileName(from)));
        return SourceSet.Read(path);
    }

    static string Peak() =>
        File.ReadLines("/proc/self/status").First(l => l.StartsWith("VmHWM:", StringComparison.Ordinal)).Split(' ', StringSplitOptions.RemoveEmptyEntries)[1];
}
