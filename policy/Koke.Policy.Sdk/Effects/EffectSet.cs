// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// The effects of a policy (stage 4; m7-plan 4.2): recorded once, when the policy is built (a
/// Build that cannot be recorded fails the generation, as a source that does not compile), and
/// declared, ids 1 on in their order, when a session or generation opens (after its reset of the
/// declarations, which forgot the ones before). kokeWM's refusals of them are logged.
/// </summary>
sealed class EffectSet
{
    /// <summary>The kinds of events the effects hear.</summary>
    public static readonly Type[] Heard = [typeof(Event.DeclarationsRefused)];

    /// <summary>The most effects declared at once (DeclarationLimits.effects at stage 4).</summary>
    public const int MaxEffects = 64;

    readonly PolicyContext _context;
    readonly IReadOnlyList<WindowEffect> _effects;
    readonly IReadOnlyList<EffectDeclaration> _declarations;

    /// <exception cref="ArgumentException">An effect falls back on itself or on one not among <paramref name="effects"/>.</exception>
    /// <exception cref="EffectException">An effect cannot be recorded.</exception>
    public EffectSet(PolicyContext context, IReadOnlyList<WindowEffect> effects)
        : this(context, [], [], effects)
    {
    }

    EffectSet(PolicyContext context, IReadOnlyList<WindowEffect> before, IReadOnlyList<EffectDeclaration> recorded, IReadOnlyList<WindowEffect> more)
    {
        _context = context;
        _effects = [.. before, .. more];
        var ids = new Dictionary<WindowEffect, EffectId>(ReferenceEqualityComparer.Instance);
        foreach (var effect in _effects) ids[effect] = new EffectId((uint)ids.Count + 1);
        _declarations = [.. recorded, .. more.Select(effect => EffectDeclaration.Of(effect, FallbackOf(effect, ids)))];
    }

    /// <summary>The effects, in the order of their ids.</summary>
    public IReadOnlyList<WindowEffect> Effects => _effects;

    /// <summary>This set with <paramref name="more"/> after its effects (ids on from its last), recording only those.</summary>
    /// <exception cref="ArgumentException">One of <paramref name="more"/> falls back on itself or on one not in the set.</exception>
    /// <exception cref="EffectException">One of <paramref name="more"/> cannot be recorded.</exception>
    public EffectSet Adding(IReadOnlyList<WindowEffect> more) => new(_context, _effects, _declarations, more);

    static EffectId? FallbackOf(WindowEffect effect, Dictionary<WindowEffect, EffectId> ids)
    {
        if (effect.Fallback is not { } fallback) return null;
        if (ReferenceEquals(fallback, effect)) throw new ArgumentException($"{effect.GetType().Name} falls back on itself");
        return ids.TryGetValue(fallback, out var id)
            ? id
            : throw new ArgumentException($"{effect.GetType().Name} falls back on {fallback.GetType().Name}, which is not declared with it");
    }

    /// <summary>The commands a session or generation opens with: every effect declared.</summary>
    public IReadOnlyList<Command> Open(World world) =>
        [.. _declarations.Select((declaration, at) => new Command.DeclareEffect(new EffectId((uint)at + 1), declaration))];

    /// <summary>What <paramref name="e"/> tells of the effects: kokeWM's refusals, logged.</summary>
    public void Handle(Changes changes, Event e)
    {
        if (e is not Event.DeclarationsRefused refused) return;
        foreach (var r in refused.Declarations.Where(r => r.Kind == DeclarationKind.Effect))
            _context.Log.WriteLine($"kokeWM refused effect {r.DeclaredId?.ToString() ?? "?"} of the policy's (command {r.Index} of its batch): {r.Detail}");
    }
}
