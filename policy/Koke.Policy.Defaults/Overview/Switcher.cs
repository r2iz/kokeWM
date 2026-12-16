// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;

namespace Koke.Policy.Defaults;

/// <summary>What <see cref="SwitcherFrame"/> writes for a window: its homography, its light and its depth.</summary>
public struct SwitcherOutputs
{
    /// <summary>The window's unit square (its frame) onto its place on the row.</summary>
    public Homography Card;

    /// <summary>Its brightness (1 chosen, else <see cref="Switcher.Dimmed"/>) and alpha (how far it faded in).</summary>
    public OverviewTint Light;

    /// <summary>The chosen window in front, the others by their distance from it, the lower first.</summary>
    public double Depth;
}

/// <summary>
/// The switcher's frame (today's <c>app/overview/switcher.rs</c>, <c>Row::place</c>): each window fits
/// a box of 30% of the output's logical width and 40% of its height (never larger than it is), the
/// boxes 20 logical px apart on a row across the middle of the output, the box of the row's scroll
/// (CHOICE_MOTION: <c>Row::slide_to</c> over the open animation, and <c>Row::close_up</c> when windows
/// at or before the chosen one go) in the middle. Mode values 0 and 1 are the output's logical width
/// and height.
/// </summary>
public sealed class SwitcherFrame : OverviewFrame<SwitcherOutputs>
{
    /// <inheritdoc/>
    protected override void Frame(ref SwitcherOutputs o, in OverviewFrameInput i)
    {
        double areaWidth = i.ModeValue(0);
        double areaHeight = i.ModeValue(1);
        double scale = i.OutputWidth / areaWidth;
        double boxWidth = areaWidth * Switcher.BoxWidth * Switcher.ThumbnailScale;
        double boxHeight = areaHeight * Switcher.BoxHeight * Switcher.ThumbnailScale;
        double width = i.Item.Right - i.Item.Left;
        double height = i.Item.Bottom - i.Item.Top;
        double fit = Math.Min(1.0, Math.Min(boxWidth / width, boxHeight / height));
        double middleX = areaWidth / 2.0 + (i.Index - i.ChoiceMotion) * (boxWidth + Switcher.Gap);
        double middleY = areaHeight / 2.0;
        o.Card.M11 = width * fit * scale;
        o.Card.M13 = (middleX - width * fit / 2.0) * scale;
        o.Card.M22 = height * fit * scale;
        o.Card.M23 = (middleY - height * fit / 2.0) * scale;
        o.Card.M33 = 1;
        o.Light.Brightness = i.Index == i.Choice ? 1.0 : Switcher.Dimmed;
        o.Light.Alpha = i.Open;
        o.Depth = Math.Abs(i.Index - i.Choice) + i.Index / 1024.0;
    }
}

/// <summary>
/// kokeWM's switcher, the default package's (O4; today's <c>app/overview/switcher.rs</c>, Wayfire's
/// 2D switcher: <c>speed = 500ms circle</c>, <c>view_thumbnail_scale = 1.0</c>): config.toml's
/// <c>switcher</c> keys (Alt+Tab; <c>switcher-backward</c>'s Alt+Shift+Tab opens it too and steps back)
/// go through the output's windows (minimized and hidden ones too, front to back) while the
/// modifier is held, from the one next to the focused one; the windows small on a row across the
/// output, the chosen one in the middle and bright, the others at 0.7, the screen behind dimmed to
/// 0.6; the row slides to the chosen window and the mode fades in over 500 ms of Wayfire's circle.
/// Tab steps on, Shift+Tab back; letting the modifier go activates the chosen window (SWITCHER) and
/// the mode closes at once.
/// </summary>
public static class Switcher
{
    /// <summary>The box a window fits in, as shares of the output's width and height (inferred).</summary>
    public const double BoxWidth = 0.3, BoxHeight = 0.4;

    /// <summary>Wayfire's <c>view_thumbnail_scale</c>.</summary>
    public const double ThumbnailScale = 1.0;

    /// <summary>Logical px between the boxes (inferred).</summary>
    public const double Gap = 20;

    /// <summary>The brightness of the windows not chosen (inferred).</summary>
    public const double Dimmed = 0.7;

    /// <summary>Wayfire's <c>speed</c>: the fade in and the slide of the row.</summary>
    public static UiAnimation Speed { get; } = new UiAnimation.Timed(TimeSpan.FromMilliseconds(500), Curve.WayfireCircle);

    /// <summary>A new switcher of the default package's mark.</summary>
    public static OverviewMode Mode() => new()
    {
        Entry = new OverviewEntry.Key("Alt+Tab") { ConfigAction = "switcher" },
        Source = OverviewSource.OutputWindows,
        Frame = new SwitcherFrame(),
        Nodes = [new OverviewNode(OverviewView.Window, "Card") { ForEach = true, Tint = "Light", Depth = "Depth" }],
        Closing = OverviewClosing.AtOnce,
        HoldsModifiers = true,
        WindowSource = ActivationSource.Switcher,
        // Black at 0.4 over the screen: the desktop at 0.6 of its brightness (inferred).
        Background = new UiColor(0x0000_0066),
        OpenAnimation = Speed,
        ModeValues =
        [
            new OverviewValue(s => s.ItemRight - s.ItemLeft, new UiAnimation.None()) { Precision = EffectPrecision.Px },
            new OverviewValue(s => s.ItemBottom - s.ItemTop, new UiAnimation.None()) { Precision = EffectPrecision.Px },
        ],
        Inputs =
        [
            new(new OverviewTrigger.Release(), new OverviewAction.ShowWindow()),
            new(new OverviewTrigger.Key("Tab"), new OverviewAction.Step(1)),
            new(new OverviewTrigger.Key("Shift+Tab"), new OverviewAction.Step(-1)),
        ],
        DefaultPackage = true,
    };
}
