// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Defaults;

/// <summary>
/// kokeWM's built-in effects as the default package declares them (stage 4; m7-plan 4.2, E4): the
/// six looks fx draws, each of the default package's mark and standing for the built-in it
/// replaces, so that a rule's or kokeWM's configuration's built-in runs it. A
/// <see cref="PolicyBuilder"/> declares them on a connection of stage 4 after the policy's own
/// effects unless the policy says <see cref="PolicyBuilder.WithoutDefaultPackage"/>; a policy that
/// gives some of them itself (to name them by its ids in <see cref="Transition.UserEffect"/>) has
/// those once.
/// </summary>
public static class DefaultEffects
{
    /// <summary>The six effects, new ones: zoom, zap, squeezimize, fade, slide and crossfade.</summary>
    public static WindowEffect[] All() =>
        [new ZoomEffect(), new ZapEffect(), new SqueezimizeEffect(), new FadeEffect(), new SlideEffect(), new CrossfadeEffect()];

    /// <summary>
    /// The default package as the hosts give it to the policies they build
    /// (<see cref="PolicyContext.DefaultPackage"/>): these six effects, the <see cref="Wobbly"/>
    /// with its rule (<see cref="WobblyRule"/>), and the four overview modes
    /// (<see cref="DefaultOverviewModes.All"/>; O4: today's Rust modes left the product path).
    /// </summary>
    public static IDefaultPackage Package { get; } = new Shipped();

    /// <summary>
    /// The default package's simulation rule, a new <see cref="Wobbly"/>'s: every window wobbles
    /// while it moves, while config.toml's <c>effects.wobbly.enabled</c> holds (J-5555: kokeWM reads
    /// it, so that it holds with no policy too).
    /// </summary>
    public static SimulationRule WobblyRule() => SimulationRule.Simulate(new Wobbly()) with { EnabledByConfig = "effects.wobbly.enabled" };

    sealed class Shipped : IDefaultPackage
    {
        public IReadOnlyList<WindowEffect> Effects() => All();

        public IReadOnlyList<SimulationRule> SimulationRules() => [WobblyRule()];

        public IReadOnlyList<OverviewMode> OverviewModes() => DefaultOverviewModes.All();
    }
}
