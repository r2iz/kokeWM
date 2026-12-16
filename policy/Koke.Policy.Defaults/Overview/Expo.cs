// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Defaults;

/// <summary>What <see cref="ExpoFrame"/> writes for a tile: its homography and its light.</summary>
public struct ExpoOutputs
{
    /// <summary>The output's unit square onto the tile as drawn.</summary>
    public Homography Tile;

    /// <summary>The tile's brightness (its driven light) and alpha (1).</summary>
    public OverviewTint Light;
}

/// <summary>
/// The expo's frame (today's <c>expo.rs</c>): the grid's tiles of the output's shape,
/// <see cref="Expo.Offset"/> logical px apart and from the output's edges, the grid in the middle,
/// seen at a zoom (OPEN) from the tile around the focus (mode values 0 and 1, logical px) filling
/// the output to the grid whole (<c>Layout::new</c>, <c>Layout::tile</c>, <c>Layout::view</c>,
/// <c>Layout::onto_tile</c>). A group's item is the output's logical rectangle, so its edges give the
/// output's logical size; the cell of item INDEX is its place row by row (a grid without holes:
/// J-6687).
/// </summary>
public sealed class ExpoFrame : OverviewFrame<ExpoOutputs>
{
    /// <inheritdoc/>
    protected override void Frame(ref ExpoOutputs o, in OverviewFrameInput i)
    {
        double width = i.Item.Right - i.Item.Left;
        double height = i.Item.Bottom - i.Item.Top;
        double scale = i.OutputWidth / width;
        double columns = i.Columns;
        double rows = i.Rows;
        double across = (width - Expo.Offset * (columns + 1.0)) / (columns * width);
        double down = (height - Expo.Offset * (rows + 1.0)) / (rows * height);
        double shrink = Math.Min(across, down);
        double tileWidth = width * shrink;
        double tileHeight = height * shrink;
        double left = (width - (columns * tileWidth + (columns - 1.0) * Expo.Offset)) / 2.0;
        double top = (height - (rows * tileHeight + (rows - 1.0) * Expo.Offset)) / 2.0;
        double x = left + SimulationMath.RemEuclid(i.Index, columns) * (tileWidth + Expo.Offset);
        double y = top + Math.Floor(i.Index / columns) * (tileHeight + Expo.Offset);
        double zoom = i.Open;
        double seenWidth = tileWidth + (width - tileWidth) * zoom;
        double seenHeight = tileHeight + (height - tileHeight) * zoom;
        double focusX = i.ModeValue(0);
        double focusY = i.ModeValue(1);
        double middleX = focusX + (width / 2.0 - focusX) * zoom;
        double middleY = focusY + (height / 2.0 - focusY) * zoom;
        double view = width / seenWidth;
        double cornerX = middleX - seenWidth / 2.0;
        double cornerY = middleY - seenHeight / 2.0;
        o.Tile.M11 = width * shrink * view * scale;
        o.Tile.M13 = (x - cornerX) * view * scale;
        o.Tile.M22 = height * shrink * view * scale;
        o.Tile.M23 = (y - cornerY) * view * scale;
        o.Tile.M33 = 1;
        o.Light.Brightness = i.ItemValue(0);
        o.Light.Alpha = 1;
    }
}

/// <summary>
/// kokeWM's expo, the default package's (O4; today's <c>app/overview/expo.rs</c>, Wayfire's values:
/// <c>duration = 300ms circle</c>, <c>offset = 10</c>, <c>inactive_brightness = 0.7</c>,
/// <c>transition_length = 200</c>, <c>background = #1A1A1AFF</c>, keys 1–9,
/// <c>keyboard_interaction = true</c>): config.toml's <c>expo</c> keys (Mod+E) open the output's
/// grid of groups, zooming out from the tile shown; the pointer chooses the tile under it, which
/// lights up while the others dim; the arrows move the choice (not past the grid's edges), Return,
/// KP_Enter and space show its group, a click shows the window under it (else the tile's group:
/// EXPO and OVERVIEW); choosing zooms into the tile chosen, a refusal back into the one shown. The
/// zoom shows the group switch, so the switch under it does not slide (today's
/// <c>overview_shows_group_switch</c>). M8 (stage 5): a window dragged out of its tile is sent
/// into the workspace whose tile it is let go on (the expo stays open), and the click runs at the
/// release; a session of stage 4 or lower gets the expo without the drop.
/// </summary>
public static class Expo
{
    /// <summary>Wayfire's <c>offset</c>: logical px between the tiles and around them.</summary>
    public const double Offset = 10;

    /// <summary>Wayfire's <c>inactive_brightness</c>: the tiles not chosen.</summary>
    public const double InactiveBrightness = 0.7;

    /// <summary>Wayfire's <c>duration</c>: the zoom out as it opens and in as it closes.</summary>
    public static UiAnimation Zoom { get; } = new UiAnimation.Timed(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle);

    /// <summary>Wayfire's <c>transition_length</c>: a tile's change of light.</summary>
    public static UiAnimation Transition { get; } = new UiAnimation.Timed(TimeSpan.FromMilliseconds(200), Curve.WayfireCircle);

    // The middle of the chosen tile, logical px (Layout::middle): `vertical` its y, else its x.
    static Sym ChosenMiddle(OverviewSymbols s, bool vertical)
    {
        Sym width = s.ItemRight - s.ItemLeft;
        Sym height = s.ItemBottom - s.ItemTop;
        Sym columns = s.Columns;
        Sym rows = s.Rows;
        Sym shrink = Sym.Min((width - Offset * (columns + 1.0)) / (columns * width), (height - Offset * (rows + 1.0)) / (rows * height));
        Sym tileWidth = width * shrink;
        Sym tileHeight = height * shrink;
        if (vertical)
        {
            Sym top = (height - (rows * tileHeight + (rows - 1.0) * Offset)) / 2.0;
            return top + Sym.Floor(s.Choice / columns) * (tileHeight + Offset) + tileHeight / 2.0;
        }
        Sym left = (width - (columns * tileWidth + (columns - 1.0) * Offset)) / 2.0;
        return left + Sym.RemEuclid(s.Choice, columns) * (tileWidth + Offset) + tileWidth / 2.0;
    }

    // Today's focus moves only as the expo opens (it stays on the tile shown) and as it closes
    // (Expo::close_into): while fully open, a target that is not finite keeps it heading where
    // it was (the driven values' rule), so that choosing moves only the light.
    static Sym Focus(OverviewSymbols s, bool vertical) => Sym.Select(s.Open >= 1.0, double.NaN, ChosenMiddle(s, vertical));

    /// <summary>A new expo of the default package's mark.</summary>
    public static OverviewMode Mode() => new()
    {
        Entry = new OverviewEntry.Key("Mod+E") { ConfigAction = "expo" },
        Source = OverviewSource.GroupGrid,
        Frame = new ExpoFrame(),
        Nodes = [new OverviewNode(OverviewView.Group, "Tile") { ForEach = true, Tint = "Light" }],
        Closing = OverviewClosing.AfterMotion,
        // Today's expo matches its keys whatever the modifiers: while Mod+E's Mod stays held, the
        // keys are read without it; the expo declares no release input (AU-1).
        HoldsModifiers = true,
        ShowsGroupSwitch = true,
        GroupCause = GroupSwitchCause.Expo,
        WindowSource = ActivationSource.Overview,
        Background = new UiColor(0x1a1a_1aff),
        OpenAnimation = Zoom,
        PointerChooses = true,
        ModeValues =
        [
            new OverviewValue(s => Focus(s, vertical: false), Zoom) { Precision = EffectPrecision.Px },
            new OverviewValue(s => Focus(s, vertical: true), Zoom) { Precision = EffectPrecision.Px },
        ],
        ItemValues = [new OverviewValue(s => Sym.Select(s.Index == s.Choice, 1.0, InactiveBrightness), Transition)],
        Inputs =
        [
            new(new OverviewTrigger.Key("Return"), new OverviewAction.ShowGroup()),
            new(new OverviewTrigger.Key("KP_Enter"), new OverviewAction.ShowGroup()),
            new(new OverviewTrigger.Key("space"), new OverviewAction.ShowGroup()),
            new(new OverviewTrigger.Key("Left"), new OverviewAction.Direction(SnapEdge.Left)),
            new(new OverviewTrigger.Key("Right"), new OverviewAction.Direction(SnapEdge.Right)),
            new(new OverviewTrigger.Key("Up"), new OverviewAction.Direction(SnapEdge.Top)),
            new(new OverviewTrigger.Key("Down"), new OverviewAction.Direction(SnapEdge.Bottom)),
            .. Enumerable.Range(1, 9).Select(n => new OverviewInput(new OverviewTrigger.Key($"{n}"), new OverviewAction.Number((uint)n))),
            .. Enumerable.Range(1, 9).Select(n => new OverviewInput(new OverviewTrigger.Key($"KP_{n}"), new OverviewAction.Number((uint)n))),
            new(new OverviewTrigger.Click(0), new OverviewAction.ShowUnderPointer()),
            // M8 (m8-plan 3.3, the user's Q7, recommendation (a)): a window dragged out of its
            // tile goes into the workspace it is let go on, the expo staying open; the click
            // above then runs at the release.
            new(new OverviewTrigger.Drop(0), OverviewAction.SendDragged()),
        ],
        DefaultPackage = true,
    };
}
