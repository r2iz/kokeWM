using System.Reflection.PortableExecutable;
using System.Runtime;
using System.Text.Json;
using Koke.Policy.Default;
using Koke.Policy.Sdk;

namespace X4;

static class Program
{
    static readonly JsonSerializerOptions Json = new() { WriteIndented = false };

    static int Main(string[] args)
    {
        Console.Out.WriteLine("main");
        Console.Out.Flush();
        var mode = args.Length > 0 ? args[0] : "";
        var opts = Options(args.Skip(1).ToArray());
        try
        {
            return mode switch
            {
                "cold" => Cold(opts),
                "warm" => Warm(opts),
                "alc" => Alc(opts),
                "latency" => Latency(opts),
                "rss" => Rss(opts),
                "r2r" => R2r(args.Skip(1).ToArray()),
                "env" => Env(),
                "alcmin" => AlcMin(opts),
                _ => Usage(),
            };
        }
        catch (Exception e)
        {
            Console.Error.WriteLine(e);
            return 1;
        }
    }

    static int Usage()
    {
        Console.Error.WriteLine("x4: cold|warm|alc|latency|rss|r2r|env [--key value ...]");
        return 2;
    }

    static Dictionary<string, string> Options(string[] args)
    {
        var o = new Dictionary<string, string>();
        for (int i = 0; i + 1 < args.Length; i += 2) o[args[i].TrimStart('-')] = args[i + 1];
        return o;
    }

    static string Opt(Dictionary<string, string> o, string key, string fallback) => o.GetValueOrDefault(key) ?? fallback;

    static void Emit(object value)
    {
        Console.Out.WriteLine(JsonSerializer.Serialize(value, Json));
        Console.Out.Flush();
    }

    static Dictionary<string, object> Describe(CompileResult r) => new()
    {
        ["ok"] = r.Success,
        ["errors"] = r.Errors,
        ["warnings"] = r.Warnings,
        ["diagnostics"] = r.Diagnostics,
        ["parseMs"] = Stats.R(r.ParseMs),
        ["createMs"] = Stats.R(r.CreateMs),
        ["emitMs"] = Stats.R(r.EmitMs),
        ["totalMs"] = Stats.R(r.TotalMs),
        ["imageBytes"] = r.Image?.Length ?? 0,
    };

    static Dictionary<string, object> Describe(Step s) => new()
    {
        ["outcome"] = s.Outcome,
        ["error"] = s.Error ?? "",
        ["compile"] = s.Compile is null ? new Dictionary<string, object>() : Describe(s.Compile),
        ["loadMs"] = Stats.R(s.LoadMs),
        ["factoryMs"] = Stats.R(s.FactoryMs),
        ["probeMs"] = Stats.R(s.ProbeMs),
        ["observed"] = s.Observed?.ToString() ?? "",
    };

    static Dictionary<string, object> EnvInfo() => new()
    {
        ["runtime"] = Environment.Version.ToString(),
        ["roslyn"] = typeof(Microsoft.CodeAnalysis.CSharp.CSharpCompilation).Assembly.GetName().Version?.ToString() ?? "",
        ["roslynPath"] = typeof(Microsoft.CodeAnalysis.CSharp.CSharpCompilation).Assembly.Location,
        ["serverGc"] = GCSettings.IsServerGC,
        ["gcLatencyMode"] = GCSettings.LatencyMode.ToString(),
        ["processors"] = Environment.ProcessorCount,
        ["diagnostics"] = Environment.GetEnvironmentVariable("DOTNET_EnableDiagnostics") ?? "",
        ["tieredPgo"] = AppContext.GetData("System.Runtime.TieredPGO")?.ToString() ?? "",
    };

    static int Env()
    {
        Emit(EnvInfo());
        return 0;
    }

    // Process start to a compiled (and with --load, loaded, created and tried) DefaultPolicy.cs.
    static int Cold(Dictionary<string, string> o)
    {
        var t0 = Clock.Now();
        var refs = Opt(o, "refs", "pack");
        var source = Sources.Read("");
        var compiler = new PolicyCompiler(RefSources.Get(refs), concurrentBuild: Opt(o, "cb", "true") == "true");
        var result = new Dictionary<string, object>
        {
            ["refs"] = refs,
            ["refCount"] = compiler.RefCount,
            ["refsMs"] = Stats.R(compiler.RefsMs),
        };
        if (Opt(o, "load", "false") == "true")
        {
            var host = new GenerationHost(compiler);
            var step = host.Replace(source, "policy-cold");
            result["mainToReadyMs"] = Stats.R(Clock.MsSince(t0));
            result["step"] = Describe(step);
        }
        else
        {
            var r = compiler.Compile(source, "policy-cold");
            result["mainToCompiledMs"] = Stats.R(Clock.MsSince(t0));
            result["compile"] = Describe(r);
        }
        Console.Out.WriteLine("done");
        Console.Out.Flush();
        result["rss"] = Mem.Status();
        Emit(result);
        return 0;
    }

    // Repeated compiles of 1-line edits in one process, then the error and throwing variants.
    static int Warm(Dictionary<string, string> o)
    {
        var refs = Opt(o, "refs", "pack");
        int n = int.Parse(Opt(o, "n", "200"));
        bool incremental = Opt(o, "incremental", "false") == "true";
        var original = Sources.Read("");
        var compiler = new PolicyCompiler(RefSources.Get(refs), concurrentBuild: Opt(o, "cb", "true") == "true");
        var totals = new List<double>();
        var emits = new List<double>();
        CompileResult? first = null;
        for (int i = 0; i < n; i++)
        {
            var r = compiler.Compile(Sources.Edit(original, i), $"policy-{i}", incremental);
            if (!r.Success) throw new InvalidOperationException($"edit {i} did not compile: {r.Diagnostics.FirstOrDefault()}");
            first ??= r;
            totals.Add(r.TotalMs);
            emits.Add(r.EmitMs);
        }
        var variants = new Dictionary<string, object>();
        foreach (var variant in new[] { "error", "throw-factory", "throw-callback" })
        {
            var source = Sources.Read(variant);
            var times = new List<double>();
            CompileResult? last = null;
            for (int i = 0; i < 20; i++)
            {
                last = compiler.Compile(source, $"policy-{variant}-{i}");
                times.Add(last.TotalMs);
            }
            variants[variant] = new Dictionary<string, object> { ["result"] = Describe(last!), ["totalMs"] = Stats.Of(times) };
        }
        Emit(new Dictionary<string, object>
        {
            ["env"] = EnvInfo(),
            ["refs"] = refs,
            ["incremental"] = incremental,
            ["cb"] = Opt(o, "cb", "true"),
            ["first"] = Describe(first!),
            ["second"] = Stats.R(totals[1]),
            ["iter2to10"] = Stats.Of(totals.Skip(1).Take(9)),
            ["iter11to50"] = Stats.Of(totals.Skip(10).Take(40)),
            ["steady"] = Stats.Of(totals.Skip(50)),
            ["steadyEmit"] = Stats.Of(emits.Skip(50)),
            ["curve"] = totals.Select(Stats.R).ToArray(),
            ["variants"] = variants,
            ["rss"] = Mem.Status(),
        });
        return 0;
    }

    // Generations in collectible contexts: each a 1-line edit; 10 does not compile, 20's factory
    // throws, 30's callback throws. With --keep, old generations are kept (the leak to compare).
    static int Alc(Dictionary<string, string> o)
    {
        var refs = Opt(o, "refs", "pack");
        int gens = int.Parse(Opt(o, "gens", "50"));
        bool keep = Opt(o, "keep", "false") == "true";
        var original = Sources.Read("");
        var compiler = new PolicyCompiler(RefSources.Get(refs), concurrentBuild: Opt(o, "cb", "true") == "true");
        var host = new GenerationHost(compiler);
        Mem.FullGc();
        var before = Mem.Status();
        int maxRounds = int.Parse(Opt(o, "rounds", "10"));
        bool probe = Opt(o, "probe", "true") == "true";
        string census = Opt(o, "census", "helper,assemblies");
        bool load = Opt(o, "load", "true") == "true";
        var rows = new List<Dictionary<string, object>>();
        var retiredAll = new List<WeakReference>();
        int mismatches = 0, uncollected = 0;
        for (int g = 1; g <= gens; g++)
        {
            string source = g switch
            {
                10 => Sources.Read("error"),
                20 => Sources.Read("throw-factory"),
                30 => Sources.Read("throw-callback"),
                _ => Sources.Edit(original, g),
            };
            var t = Clock.Now();
            var step = load
                ? host.Replace(source, $"policy-gen-{g}", keepOld: keep, probe: probe)
                : new Step { Outcome = "compiled-only", Compile = compiler.Compile(source, $"policy-gen-{g}") };
            double replaceMs = Clock.MsSince(t);
            var row = Describe(step);
            row["gen"] = g;
            row["replaceMs"] = Stats.R(replaceMs);
            if (probe && step.Outcome == "activated" && step.Observed != Sources.Expected(g)) mismatches++;
            if (step.Retired is { } retired)
            {
                retiredAll.Add(retired);
                var (rounds, ms, collected) = GenerationHost.WaitCollected(retired, maxRounds);
                row["unloadRounds"] = rounds;
                row["unloadMs"] = Stats.R(ms);
                row["collected"] = collected;
                if (!collected) uncollected++;
            }
            else if (keep) Mem.FullGc();
            // "inline" enumerates AssemblyLoadContext.All in this loop's own frame (keeps a context alive under tier-0).
            if (census.Contains("inline")) row["contexts"] = System.Runtime.Loader.AssemblyLoadContext.All.Count();
            if (census.Contains("helper")) row["contexts"] = CountContexts();
            if (census.Contains("assemblies")) row["assemblies"] = AppDomain.CurrentDomain.GetAssemblies().Length;
            row["rss"] = Mem.Status();
            rows.Add(row);
        }
        var sweep = Clock.Now();
        int sweepRounds = 0;
        while (retiredAll.Any(w => w.IsAlive) && sweepRounds < 50)
        {
            GC.Collect();
            GC.WaitForPendingFinalizers();
            sweepRounds++;
        }
        double sweepMs = Clock.MsSince(sweep);
        Mem.FullGc();
        Emit(new Dictionary<string, object>
        {
            ["env"] = EnvInfo(),
            ["refs"] = refs,
            ["keep"] = keep,
            ["probe"] = probe,
            ["load"] = load,
            ["maxRounds"] = maxRounds,
            ["retired"] = retiredAll.Count,
            ["aliveAtEnd"] = retiredAll.Count(w => w.IsAlive),
            ["sweepRounds"] = sweepRounds,
            ["sweepMs"] = Stats.R(sweepMs),
            ["census"] = census,
            ["before"] = before,
            ["after"] = Mem.Status(),
            ["mismatches"] = mismatches,
            ["uncollected"] = uncollected,
            ["rows"] = rows,
        });
        return 0;
    }

    [System.Runtime.CompilerServices.MethodImpl(System.Runtime.CompilerServices.MethodImplOptions.NoInlining)]
    static int CountContexts() => System.Runtime.Loader.AssemblyLoadContext.All.Count();

    // Isolates what keeps a retired context alive: precompiled images or a compile per step,
    // with or without listing types and calling the factory.
    static int AlcMin(Dictionary<string, string> o)
    {
        int gens = int.Parse(Opt(o, "gens", "10"));
        bool compileEach = Opt(o, "compile", "true") == "true";
        bool types = Opt(o, "types", "true") == "true";
        bool factory = Opt(o, "factory", "true") == "true";
        var original = Sources.Read("");
        var compiler = new PolicyCompiler(RefSources.Get("pack"), concurrentBuild: true);
        var images = compileEach ? [] : Enumerable.Range(0, gens).Select(i => compiler.Compile(Sources.Edit(original, i), $"p-{i}").Image!).ToList();
        bool overlap = Opt(o, "overlap", "false") == "true";
        var rounds = new List<int>();
        var holder = new PolicyLoadContext?[1];
        var policyHolder = new object?[1];
        for (int g = 0; g < gens; g++)
        {
            var image = compileEach ? compiler.Compile(Sources.Edit(original, g), $"p-{g}").Image! : images[g];
            var weak = overlap ? Swap(holder, policyHolder, image, $"p-{g}", types, factory) : LoadOnce(image, $"p-{g}", types, factory);
            if (weak is not null) rounds.Add(GenerationHost.WaitCollected(weak, 30).Rounds);
        }
        Emit(new Dictionary<string, object>
        {
            ["compileEach"] = compileEach, ["types"] = types, ["factory"] = factory,
            ["tiered"] = Environment.GetEnvironmentVariable("DOTNET_TieredCompilation") ?? "",
            ["overlap"] = overlap,
            ["rounds"] = rounds,
        });
        return 0;
    }

    // Loads the new context, then unloads the one held before (no types, no calls).
    [System.Runtime.CompilerServices.MethodImpl(System.Runtime.CompilerServices.MethodImplOptions.NoInlining)]
    static WeakReference? Swap(PolicyLoadContext?[] holder, object?[] policyHolder, byte[] image, string name, bool types, bool factory)
    {
        var context = new PolicyLoadContext(name);
        var assembly = context.LoadFromStream(new MemoryStream(image));
        if (types)
        {
            var method = assembly.GetExportedTypes()
                .SelectMany(t => t.GetMethods(System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static))
                .First(m => m.ReturnType == typeof(IPolicy));
            policyHolder[0] = factory ? method.Invoke(null, [null]) : null;
        }
        var old = holder[0];
        holder[0] = context;
        if (old is null) return null;
        old.Unload();
        return new WeakReference(old);
    }

    [System.Runtime.CompilerServices.MethodImpl(System.Runtime.CompilerServices.MethodImplOptions.NoInlining)]
    static WeakReference LoadOnce(byte[] image, string name, bool types, bool factory)
    {
        var context = new PolicyLoadContext(name);
        var assembly = context.LoadFromStream(new MemoryStream(image));
        if (types)
        {
            var method = assembly.GetExportedTypes()
                .SelectMany(t => t.GetMethods(System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static))
                .First(m => m.ReturnType == typeof(IPolicy));
            if (factory) method.Invoke(null, [null]);
        }
        context.Unload();
        return new WeakReference(context);
    }

    // The probes alone (--where none), or while compiling in a loop on the pool or a thread.
    static int Latency(Dictionary<string, string> o)
    {
        var refs = Opt(o, "refs", "pack");
        var where = Opt(o, "where", "none");
        bool cb = Opt(o, "cb", "true") == "true";
        bool nice = Opt(o, "nice", "false") == "true";
        bool cycle = Opt(o, "cycle", "false") == "true";
        double seconds = double.Parse(Opt(o, "seconds", "15"));
        var original = Sources.Read("");
        using var probes = new Probes(DefaultPolicy.Create());
        Thread.Sleep(1000);
        probes.SetPhase("baseline");
        Thread.Sleep(3000);
        var compileTimes = new List<double>();
        int iterations = 0, uncollected = 0;
        double coldMs = 0;
        if (where == "none")
        {
            probes.SetPhase("idle");
            Thread.Sleep(TimeSpan.FromSeconds(seconds));
        }
        else
        {
            probes.SetPhase("cold");
            var start = Clock.Now();
            long deadline = start + (long)(seconds * System.Diagnostics.Stopwatch.Frequency);
            PolicyCompiler? compiler = null;
            GenerationHost? host = null;
            void Iteration(int i)
            {
                var t = Clock.Now();
                compiler ??= new PolicyCompiler(RefSources.Get(refs), cb);
                if (cycle)
                {
                    host ??= new GenerationHost(compiler);
                    var step = host.Replace(Sources.Edit(original, i), $"policy-{i}");
                    if (step.Retired is { } retired && !GenerationHost.WaitCollected(retired).Collected) uncollected++;
                }
                else
                {
                    var r = compiler.Compile(Sources.Edit(original, i), $"policy-{i}");
                    if (!r.Success) throw new InvalidOperationException("edit did not compile");
                }
                double ms = Clock.MsSince(t);
                compileTimes.Add(ms);
                if (i == 0)
                {
                    coldMs = ms;
                    probes.SetPhase("warm");
                }
            }
            if (where == "pool")
            {
                for (int i = 0; Clock.Now() < deadline; i++)
                {
                    int k = i;
                    Task.Run(() => Iteration(k)).Wait();
                    iterations++;
                }
            }
            else
            {
                var thread = new Thread(() =>
                {
                    if (nice) Native.NiceThisThread(19);
                    for (int i = 0; Clock.Now() < deadline; i++)
                    {
                        Iteration(i);
                        iterations++;
                    }
                }) { IsBackground = true, Name = "x4-compile" };
                thread.Start();
                thread.Join();
            }
            probes.SetPhase("after");
            Thread.Sleep(1000);
        }
        var report = probes.Report();
        Emit(new Dictionary<string, object>
        {
            ["env"] = EnvInfo(),
            ["refs"] = refs,
            ["where"] = where,
            ["cb"] = cb,
            ["nice"] = nice,
            ["cycle"] = cycle,
            ["iterations"] = iterations,
            ["coldCompileMs"] = Stats.R(coldMs),
            ["warmCompileMs"] = Stats.Of(compileTimes.Skip(1)),
            ["uncollected"] = uncollected,
            ["phases"] = report,
            ["rss"] = Mem.Status(),
        });
        return 0;
    }

    // A host-like process (the default policy serving the probes' requests) before and after Roslyn.
    static int Rss(Dictionary<string, string> o)
    {
        var refs = Opt(o, "refs", "pack");
        var points = new Dictionary<string, object> { ["start"] = Mem.Status() };
        IPolicy policy = DefaultPolicy.Create();
        policy.Connected();
        for (int i = 0; i < 200; i++) policy.Decide(Worlds.OneWindow(), Worlds.Manage());
        using (var probes = new Probes(policy))
        {
            Thread.Sleep(2000);
            Mem.FullGc();
            points["hostLike"] = Mem.Status();
            var original = Sources.Read("");
            var compiler = new PolicyCompiler(RefSources.Get(refs), concurrentBuild: true);
            var host = new GenerationHost(compiler);
            host.Replace(Sources.Edit(original, 0), "policy-0");
            points["firstGeneration"] = Mem.Status();
            Mem.FullGc();
            points["firstGenerationAfterGc"] = Mem.Status();
            for (int i = 1; i <= 20; i++)
            {
                var step = host.Replace(Sources.Edit(original, i), $"policy-{i}");
                if (step.Retired is { } retired) GenerationHost.WaitCollected(retired);
            }
            points["after20Generations"] = Mem.Status();
            Mem.FullGc();
            points["after20GenerationsAfterGc"] = Mem.Status();
            Thread.Sleep(1000);
        }
        Emit(new Dictionary<string, object> { ["env"] = EnvInfo(), ["refs"] = refs, ["points"] = points });
        return 0;
    }

    // ReadyToRun: a CLI header with the IL-library flag and a managed native header.
    static int R2r(string[] paths)
    {
        foreach (var path in paths)
        {
            using var stream = File.OpenRead(path);
            using var pe = new PEReader(stream);
            var cor = pe.PEHeaders.CorHeader;
            Emit(new Dictionary<string, object>
            {
                ["path"] = path,
                ["bytes"] = new FileInfo(path).Length,
                ["corFlags"] = cor is null ? "" : cor.Flags.ToString(),
                ["managedNativeHeaderSize"] = cor?.ManagedNativeHeaderDirectory.Size ?? 0,
                ["readyToRun"] = cor is not null && cor.ManagedNativeHeaderDirectory.Size > 0,
            });
        }
        return 0;
    }
}
