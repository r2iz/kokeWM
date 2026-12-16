// SPDX-License-Identifier: GPL-3.0-or-later
// O1's overview sample (m7-plan 4.6, the freeze table 1.4): four small frame programs, one per
// source kind, each reading the overview symbols, driven values and config values it needs and
// writing a homography, a tint and a depth per node. Not the default package's four modes (O4):
// shapes only, for the wire fixture overview-sample and koke-ir's golden overview-sdk.
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Sdk.Simulations;

namespace Samples;

public struct TileOutputs
{
    public Homography Tile;
    public OverviewTint Light;
}

/// <summary>A grid of groups that zooms out as it opens (expo's shape): one tile per item.</summary>
public sealed class GridFrame : OverviewFrame<TileOutputs>
{
    protected override void Frame(ref TileOutputs o, in OverviewFrameInput i)
    {
        double columns = Math.Max(i.Columns, 1);
        double rows = Math.Max(i.Rows, 1);
        double column = SimulationMath.RemEuclid(i.Index, columns);
        double row = Math.Floor(i.Index / columns);
        double zoom = i.ModeValue(0);
        double width = i.OutputWidth / columns * zoom;
        double height = i.OutputHeight / rows * zoom;
        double t = i.Open;
        o.Tile.M11 = (1 - t) * i.OutputWidth + t * width;
        o.Tile.M22 = (1 - t) * i.OutputHeight + t * height;
        o.Tile.M13 = t * (column * i.OutputWidth / columns + (i.OutputWidth / columns - width) / 2);
        o.Tile.M23 = t * (row * i.OutputHeight / rows + (i.OutputHeight / rows - height) / 2);
        o.Tile.M33 = 1;
        o.Light.Brightness = i.ItemValue(0);
        o.Light.Alpha = 1;
    }
}

public struct FaceOutputs
{
    public Homography Face;
    public OverviewTint Light;
    public double Depth;
}

/// <summary>A row of groups turned by a drag (the cube's shape): faces around a circle, nearer ones drawn last.</summary>
public sealed class RowFrame : OverviewFrame<FaceOutputs>
{
    static double Facing(double angle) => Math.Cos(angle);

    protected override void Frame(ref FaceOutputs o, in OverviewFrameInput i)
    {
        double count = Math.Max(i.Count, 1);
        double angle = i.DragX + i.Index * (2 * Math.PI / count);
        double zoom = SimulationMath.Clamp(i.Config("effects.cube.zoom") + i.Wheel, 0.1, 2);
        double facing = Facing(angle);
        double width = i.OutputWidth * zoom * Math.Abs(facing);
        double height = i.OutputHeight * zoom;
        double center = i.OutputWidth / 2 + Math.Sin(angle) * i.OutputWidth / 2 * zoom;
        o.Face.M11 = width;
        o.Face.M13 = center - width / 2;
        o.Face.M22 = height;
        o.Face.M23 = (i.OutputHeight - height) / 2 + i.DragY * i.OutputHeight * 0.1;
        o.Face.M31 = Math.Sin(angle) * 0.2;
        o.Face.M33 = 1;
        o.Light.Brightness = i.Config("effects.cube.light") > 0.5 ? 0.5 + 0.5 * Math.Max(facing, 0) : 1;
        o.Light.Alpha = i.Open;
        o.Depth = -facing;
    }
}

public struct CardOutputs
{
    public Homography Card;
    public OverviewTint Light;
}

/// <summary>A row of window miniatures that scrolls with the choice (the switcher's shape).</summary>
public sealed class CardsFrame : OverviewFrame<CardOutputs>
{
    const double Side = 200;

    protected override void Frame(ref CardOutputs o, in OverviewFrameInput i)
    {
        double width = Math.Max(i.Item.Right - i.Item.Left, 1);
        double height = Math.Max(i.Item.Bottom - i.Item.Top, 1);
        double scale = Side / Math.Max(width, height);
        double x = i.OutputWidth / 2 + (i.Index - i.ChoiceMotion) * (Side + 20) - width * scale / 2;
        o.Card.M11 = width * scale;
        o.Card.M13 = x;
        o.Card.M22 = height * scale;
        o.Card.M23 = (i.OutputHeight - height * scale) / 2;
        o.Card.M33 = 1;
        o.Light.Brightness = 1;
        o.Light.Alpha = i.Open * i.ItemValue(0);
    }
}

public struct InPlaceOutputs
{
    public Homography Whole;
    public OverviewTint Light;
}

/// <summary>The live windows where they are, dimmed as it opens (the fast switcher's shape).</summary>
public sealed class InPlaceFrame : OverviewFrame<InPlaceOutputs>
{
    protected override void Frame(ref InPlaceOutputs o, in OverviewFrameInput i)
    {
        o.Whole.M11 = i.OutputWidth;
        o.Whole.M22 = i.OutputHeight;
        o.Whole.M33 = 1;
        o.Light.Brightness = 1;
        o.Light.Alpha = 1 - 0.5 * i.Open;
    }
}
