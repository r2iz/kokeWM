using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.Loader;
using Koke.Policy.Sdk;
using Koke.Policy.Wire.V1;

namespace X4;

// Resolves nothing itself: Sdk, Wire, Google.Protobuf and the framework come from the default context.
sealed class PolicyLoadContext(string name) : AssemblyLoadContext(name, isCollectible: true)
{
    protected override Assembly? Load(AssemblyName assemblyName) => null;
}

sealed class Generation(PolicyLoadContext context, IPolicy policy)
{
    public PolicyLoadContext Context { get; } = context;
    public IPolicy Policy { get; } = policy;
    public WeakReference Weak { get; } = new(context);
}

/// <summary>What one attempt to put a new source in place did.</summary>
sealed class Step
{
    public string Outcome = "";
    public string? Error;
    public CompileResult? Compile;
    public double LoadMs, FactoryMs, ProbeMs;
    public WindowState? Observed;
    // The context that was let go of (the old generation, or a candidate that failed).
    public WeakReference? Retired;
}

/// <summary>Holds the policy generation in use and replaces it from source.</summary>
sealed class GenerationHost(PolicyCompiler compiler)
{
    Generation? _current;
    readonly List<Generation> _kept = [];

    public bool HasCurrent => _current is not null;

    /// <summary>
    /// Compiles <paramref name="source"/>, loads it into a new collectible context, creates its
    /// policy and tries it (Connected, then the Alt+Mod+F callback); only then makes it current
    /// and unloads the previous one (or keeps it, with <paramref name="keepOld"/>).
    /// </summary>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public Step Replace(string source, string name, bool incremental = false, bool keepOld = false, bool probe = true)
    {
        var step = new Step { Compile = compiler.Compile(source, name, incremental) };
        if (!step.Compile.Success)
        {
            step.Outcome = "compile-error";
            step.Error = step.Compile.Diagnostics.FirstOrDefault();
            return step;
        }
        var candidate = Load(step.Compile.Image!, name, step);
        if (candidate is null) return step;
        var t = Clock.Now();
        try
        {
            if (probe) step.Observed = Probe(candidate.Policy);
        }
        catch (Exception e)
        {
            step.ProbeMs = Clock.MsSince(t);
            step.Outcome = "probe-threw";
            step.Error = $"{e.GetType().Name}: {e.Message}";
            step.Retired = candidate.Weak;
            candidate.Context.Unload();
            return step;
        }
        step.ProbeMs = Clock.MsSince(t);
        var old = _current;
        _current = candidate;
        step.Outcome = "activated";
        if (old is not null)
        {
            if (keepOld) _kept.Add(old);
            else
            {
                step.Retired = old.Weak;
                old.Context.Unload();
            }
        }
        return step;
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    static Generation? Load(byte[] image, string name, Step step)
    {
        var t0 = Clock.Now();
        var context = new PolicyLoadContext(name);
        try
        {
            var assembly = context.LoadFromStream(new MemoryStream(image));
            var factory = assembly.GetExportedTypes()
                .SelectMany(t => t.GetMethods(System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static))
                .FirstOrDefault(m => m.ReturnType == typeof(IPolicy) && m.GetParameters().All(p => p.IsOptional))
                ?? throw new InvalidOperationException("no public static factory of IPolicy");
            step.LoadMs = Clock.MsSince(t0);
            var t1 = Clock.Now();
            var policy = (IPolicy)factory.Invoke(null, [.. factory.GetParameters().Select(p => p.DefaultValue)])!;
            step.FactoryMs = Clock.MsSince(t1);
            return new Generation(context, policy);
        }
        catch (Exception e)
        {
            var inner = e is TargetInvocationException { InnerException: { } i } ? i : e;
            step.Outcome = "factory-threw";
            step.Error = $"{inner.GetType().Name}: {inner.Message}";
            step.Retired = new WeakReference(context);
            context.Unload();
            return null;
        }
    }

    // Connected (the SetBindings), then the Alt+Mod+F callback on a focused normal window: the
    // state it sets is what the edited line chose.
    static WindowState? Probe(IPolicy policy)
    {
        var opening = policy.Connected();
        var bindings = opening.FirstOrDefault(c => c.KindCase == Command.KindOneofCase.SetBindings)?.SetBindings
            ?? throw new InvalidOperationException("no SetBindings");
        var fullscreen = bindings.Bindings.Single(b => b.Spec == "Alt+Mod+F").Action.Callback;
        var reply = policy.Decide(Worlds.OneWindow(), Worlds.Binding(fullscreen.Value));
        policy.Decide(Worlds.OneWindow(), Worlds.Manage());
        var commands = reply.Commands?.Commands_.Concat(policy.TakeCommands()) ?? policy.TakeCommands();
        return commands.FirstOrDefault(c => c.KindCase == Command.KindOneofCase.SetState)?.SetState.State;
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    public Reply? Decide(World world, Request request) => _current?.Policy.Decide(world, request);

    /// <summary>Collects until <paramref name="weak"/> is gone (at most 10 rounds).</summary>
    public static (int Rounds, double Ms, bool Collected) WaitCollected(WeakReference weak, int maxRounds = 10)
    {
        var t = Clock.Now();
        int rounds = 0;
        while (weak.IsAlive && rounds < maxRounds)
        {
            GC.Collect();
            GC.WaitForPendingFinalizers();
            rounds++;
        }
        return (rounds, Clock.MsSince(t), !weak.IsAlive);
    }
}

static class Worlds
{
    static PolicyWindowId Id(uint index) => new() { Index = index, Generation = 0 };

    static Rect R(double x, double y, double w, double h) => new() { X = x, Y = y, Width = w, Height = h };

    public static World OneWindow()
    {
        var world = new World
        {
            Serial = 1,
            Outputs =
            {
                new OutputInfo
                {
                    Id = new PolicyOutputId { Value = 0 },
                    Identity = new HeadIdentity { Make = "Maker", Model = "27M2V", Connector = "DP-0" },
                    Rect = R(0, 0, 1920, 1080),
                    Usable = R(0, 30, 1920, 1050),
                    Scale = 1,
                    Powered = true,
                },
            },
            KeyboardOwnerKind = OwnerKind.None,
            Pointer = new Point { X = 10, Y = 10 },
        };
        world.Windows.Add(new WindowInfo
        {
            Id = Id(1),
            Rect = R(100, 100, 400, 300),
            Output = new PolicyOutputId { Value = 0 },
            State = WindowState.Normal,
        });
        world.Stack.Add(Id(1));
        world.WindowFocus = Id(1);
        return world;
    }

    public static Request Manage() => new()
    {
        Seq = 1,
        BudgetMs = 100,
        Manage = new Manage { Id = Id(99), Hints = new ManageHints { AppId = "foot", Requested = WindowState.Normal } },
    };

    public static Request Binding(uint callback) =>
        new() { Seq = 3, BudgetMs = 50, Binding = new Binding { Callback = new CallbackId { Value = callback } } };
}

static class Sources
{
    const string Line = "        if (changes.World.Focused() is { } focused) changes.ToggleState(focused.Id, WindowState.Fullscreen);";

    static string Dir => Environment.GetEnvironmentVariable("X4_POLICIES")
        ?? Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..", "..", "..", "..", "policies"));

    public static string Read(string variant) =>
        File.ReadAllText(Path.Combine(Dir, variant == "" ? "DefaultPolicy.cs" : $"DefaultPolicy.{variant}.cs"));

    /// <summary>DefaultPolicy.cs with its Alt+Mod+F line edited for edit <paramref name="n"/>: maximize when odd.</summary>
    public static string Edit(string original, int n)
    {
        if (!original.Contains(Line)) throw new InvalidOperationException("the edited line is not in the source");
        var state = n % 2 == 0 ? "Fullscreen" : "Maximized";
        return original.Replace(Line, Line.Replace("WindowState.Fullscreen);", $"WindowState.{state}); // edit {n}"));
    }

    public static WindowState Expected(int n) => n % 2 == 0 ? WindowState.Fullscreen : WindowState.Maximized;
}
