// SPDX-License-Identifier: GPL-3.0-or-later
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.Loader;
using Koke.Policy.Sdk;

namespace Koke.Policy.Host;

/// <summary>One generation of the policy: the policy built, and what it was built from.</summary>
sealed class Generation
{
    // The context that holds the generation's assembly, none for the built-in policy.
    AssemblyLoadContext? _context;

    Generation(int number, string hash, IPolicy policy, AssemblyLoadContext? context)
    {
        Number = number;
        Hash = hash;
        Policy = policy;
        _context = context;
    }

    /// <summary>The hash of the built-in policy (the default one compiled into the host).</summary>
    public const string Builtin = "builtin";

    /// <summary>Its number in the host's process, from 0.</summary>
    public int Number { get; }

    /// <summary>The hash of its source, or <see cref="Builtin"/>.</summary>
    public string Hash { get; }

    /// <summary>The policy.</summary>
    public IPolicy Policy { get; }

    /// <summary>The built-in policy, built by <paramref name="create"/>.</summary>
    public static Generation OfBuiltin(int number, Func<PolicyContext, IPolicy> create, PolicyContext context) =>
        new(number, Builtin, create(context), null);

    /// <summary>A generation whose policy lives in <paramref name="context"/>.</summary>
    public static Generation Of(int number, string hash, IPolicy policy, AssemblyLoadContext context) =>
        new(number, hash, policy, context);

    /// <summary>
    /// Lets the generation's assembly go, if it has one: a reference that dies once nothing holds
    /// the generation's code any more (its policy dropped, no thread or timer of it left).
    /// </summary>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public WeakReference? Unload()
    {
        if (_context is not { } context) return null;
        _context = null;
        return GenerationLoader.LetGo(context);
    }
}

/// <summary>Why an image did not become a generation.</summary>
sealed class GenerationLoadException(string message, Exception? inner = null) : Exception(message, inner);

/// <summary>
/// Loads compiled policies as generations, each in a collectible context of its own, and counts
/// the generations it let go that are still held (m3-plan 3.29, X4). The SDK and the framework
/// come from the default context, so that a generation's <see cref="IPolicy"/> is the host's.
/// Everything that touches a generation's context is in a small method of its own that is never
/// inlined: X4 found tier-0 code keeping a long-running method's temporaries alive, and with them
/// a generation, until that method ended.
/// </summary>
sealed class GenerationLoader
{
    readonly List<WeakReference> _unloaded = [];

    /// <summary>
    /// The generation <paramref name="number"/> of <paramref name="image"/>: its assembly loaded,
    /// and its policy built by its <see cref="PolicyEntryAttribute"/> method with <paramref name="context"/>.
    /// </summary>
    /// <remarks>
    /// Nothing else is thrown: an image that is no assembly or whose entry cannot be called is a
    /// load that failed too. A context whose load failed is let go and counted like any other,
    /// since the entry may have left a thread, a timer or a handler of it behind before it threw.
    /// </remarks>
    /// <exception cref="GenerationLoadException">The image is no assembly, has no single entry the host can call, or the entry threw.</exception>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public Generation Load(int number, PolicyImage image, PolicyContext context)
    {
        var alc = new GenerationContext($"koke-policy-{number}");
        try
        {
            var create = Entry(alc.LoadFromStream(new MemoryStream(image.Assembly)));
            IPolicy policy;
            try
            {
                policy = create(context) ?? throw new GenerationLoadException("the policy's entry returned no policy");
            }
            catch (Exception e) when (e is not GenerationLoadException)
            {
                throw new GenerationLoadException($"the policy's entry threw: {e}", e);
            }
            return Generation.Of(number, image.Source.Hash, policy, alc);
        }
        catch (Exception e)
        {
            _unloaded.Add(LetGo(alc));
            if (e is GenerationLoadException) throw;
            throw new GenerationLoadException($"the policy image could not be loaded: {e.Message}", e);
        }
    }

    /// <summary>Unloads <paramref name="context"/>: a reference that dies once nothing holds its code any more.</summary>
    [MethodImpl(MethodImplOptions.NoInlining)]
    internal static WeakReference LetGo(AssemblyLoadContext context)
    {
        var gone = new WeakReference(context, trackResurrection: true);
        context.Unload();
        return gone;
    }

    /// <summary>Lets <paramref name="generation"/> go; it counts as held until nothing holds it.</summary>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public void Unload(Generation generation)
    {
        if (generation.Unload() is { } gone) _unloaded.Add(gone);
    }

    /// <summary>
    /// The generations let go before the last one that are still alive: held by something (a
    /// thread, a timer, a handler of the default context) or not collected yet. The last one let
    /// go is not counted: unloading takes a collection or two. With <paramref name="collect"/>,
    /// and when one is alive, it collects twice first (some 13–27 ms, X4), so that only those
    /// that stay held count.
    /// </summary>
    [MethodImpl(MethodImplOptions.NoInlining)]
    public int Held(bool collect)
    {
        var last = _unloaded.Count > 0 ? _unloaded[^1] : null;
        var settled = _unloaded.Count > 0 ? _unloaded[..^1] : [];
        if (collect && settled.Any(IsAlive))
        {
            for (int i = 0; i < 2; i++)
            {
                GC.Collect();
                GC.WaitForPendingFinalizers();
            }
        }
        // The last one stays last even once collected, so that the next count leaves it out
        // instead of an older one still held.
        _unloaded.RemoveAll(w => w != last && !IsAlive(w));
        return settled.Count(IsAlive);
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    static bool IsAlive(WeakReference reference) => reference.IsAlive;

    // The image's one public static method marked [PolicyEntry], as a delegate.
    [MethodImpl(MethodImplOptions.NoInlining)]
    static Func<PolicyContext, IPolicy> Entry(Assembly assembly)
    {
        MethodInfo[] entries;
        try
        {
            entries = [.. assembly.GetTypes()
                .SelectMany(t => t.GetMethods(System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static | System.Reflection.BindingFlags.DeclaredOnly))
                .Where(m => m.IsDefined(typeof(PolicyEntryAttribute), inherit: false))];
        }
        catch (ReflectionTypeLoadException e)
        {
            throw new GenerationLoadException($"the policy's types do not load: {e.LoaderExceptions.FirstOrDefault()?.Message}", e);
        }
        if (entries.Length != 1)
            throw new GenerationLoadException(
                $"the policy has {entries.Length} [PolicyEntry] methods; it needs one: public static IPolicy Create(PolicyContext context)");
        var entry = entries[0];
        // A delegate binds neither an open generic method nor a value type returned as IPolicy.
        if (entry.ContainsGenericParameters)
            throw new GenerationLoadException(
                $"the policy's entry {entry.DeclaringType?.FullName}.{entry.Name} is generic; it needs to be public static IPolicy {entry.Name}(PolicyContext context) of a type that is not generic");
        if (entry.ReturnType.IsValueType)
            throw new GenerationLoadException(
                $"the policy's entry {entry.DeclaringType?.FullName}.{entry.Name} returns a value type ({entry.ReturnType.Name}); it needs to return IPolicy or a class");
        var parameters = entry.GetParameters();
        if (!typeof(IPolicy).IsAssignableFrom(entry.ReturnType) || parameters.Length != 1 || parameters[0].ParameterType != typeof(PolicyContext))
            throw new GenerationLoadException(
                $"the policy's entry {entry.DeclaringType?.FullName}.{entry.Name} is not public static IPolicy {entry.Name}(PolicyContext context)");
        return entry.CreateDelegate<Func<PolicyContext, IPolicy>>();
    }

    /// <summary>A generation's own collectible context; everything it does not hold comes from the default one.</summary>
    sealed class GenerationContext(string name) : AssemblyLoadContext(name, isCollectible: true)
    {
        protected override Assembly? Load(AssemblyName assemblyName) => null;
    }
}
