// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;

namespace Koke.Policy.Defaults;

/// <summary>What <see cref="FastSwitcherFrame"/> writes for a window: where it is, and its alpha.</summary>
public struct FastSwitcherOutputs
{
    /// <summary>The window's unit square (its frame) onto itself where it is.</summary>
    public Homography Window;

    /// <summary>Its brightness (1) and alpha (1 chosen, else <see cref="FastSwitcher.InactiveAlpha"/>).</summary>
    public OverviewTint Light;
}

/// <summary>
/// The fast switcher's frame (today's <c>fast_switcher.rs</c>, <c>fast_switcher_in_place</c>): each
/// window stays where it is, the chosen one whole, the others at <see cref="FastSwitcher.InactiveAlpha"/>.
/// Mode value 0 is the output's logical width (the frame's scale).
/// </summary>
public sealed class FastSwitcherFrame : OverviewFrame<FastSwitcherOutputs>
{
    /// <inheritdoc/>
    protected override void Frame(ref FastSwitcherOutputs o, in OverviewFrameInput i)
    {
        double scale = i.OutputWidth / i.ModeValue(0);
        o.Window.M11 = (i.Item.Right - i.Item.Left) * scale;
        o.Window.M13 = i.Item.Left * scale;
        o.Window.M22 = (i.Item.Bottom - i.Item.Top) * scale;
        o.Window.M23 = i.Item.Top * scale;
        o.Window.M33 = 1;
        o.Light.Brightness = 1;
        o.Light.Alpha = i.Index == i.Choice ? 1.0 : FastSwitcher.InactiveAlpha;
    }
}

/// <summary>
/// kokeWM's fast switcher, the default package's (O4; today's <c>app/overview/fast_switcher.rs</c>,
/// Wayfire's fast-switcher: <c>inactive_alpha = 0.7</c>): config.toml's <c>fast-switcher</c> keys
/// (Alt+Escape; <c>fast-switcher-backward</c>'s Alt+Shift+Escape opens it too and steps back) go
/// through the output's shown windows while the modifier is held, from the one next to the focused
/// one, the chosen one drawn in front as it is and the others at 0.7; Escape steps on, Shift+Escape
/// back; letting the modifier go activates the chosen window (SWITCHER) and the mode closes at
/// once. Its nodes are one per window and its background transparent (J-6835): the live windows
/// show where they are.
/// </summary>
public static class FastSwitcher
{
    /// <summary>Wayfire's <c>inactive_alpha</c>.</summary>
    public const double InactiveAlpha = 0.7;

    /// <summary>A new fast switcher of the default package's mark.</summary>
    public static OverviewMode Mode() => new()
    {
        Entry = new OverviewEntry.Key("Alt+Escape") { ConfigAction = "fast-switcher" },
        Source = OverviewSource.ShownOutputWindows,
        Frame = new FastSwitcherFrame(),
        Nodes = [new OverviewNode(OverviewView.WindowsInPlace, "Window") { ForEach = true, Tint = "Light" }],
        Closing = OverviewClosing.AtOnce,
        HoldsModifiers = true,
        WindowSource = ActivationSource.Switcher,
        Background = new UiColor(0),
        OpenAnimation = new UiAnimation.None(),
        ModeValues = [new OverviewValue(s => s.ItemRight - s.ItemLeft, new UiAnimation.None()) { Precision = EffectPrecision.Px }],
        Inputs =
        [
            new(new OverviewTrigger.Release(), new OverviewAction.ShowWindow()),
            new(new OverviewTrigger.Key("Escape"), new OverviewAction.Step(1)),
            new(new OverviewTrigger.Key("Shift+Escape"), new OverviewAction.Step(-1)),
        ],
        DefaultPackage = true,
    };
}
