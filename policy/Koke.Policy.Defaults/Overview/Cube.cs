// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Defaults;

/// <summary>What <see cref="CubeFrame"/> writes for a face: its homography, its light and its depth.</summary>
public struct CubeOutputs
{
    /// <summary>The output's unit square (the face's group at the output's size) onto the output in perspective.</summary>
    public Homography Face;

    /// <summary>The face's brightness (the facing light with <c>effects.cube.light</c>) and alpha (1).</summary>
    public OverviewTint Light;

    /// <summary>The eye-space z of the face's middle (larger is farther).</summary>
    public double Depth;
}

/// <summary>
/// The cube's frame (today's <c>app/overview/cube/prism.rs</c>, our own model): the row's groups
/// on the faces of a prism of COUNT faces as large as the output, face INDEX turned by the spin
/// (DRAG_X) about the vertical axis, tilted (−DRAG_Y, within ±45° by the drag; brought back with
/// OPEN as the cube closes) and moved back (OPEN × (1.5 + <c>effects.cube.zoom</c> + WHEEL)
/// half-heights), seen in perspective at a vertical field of view of 45° from at least half again
/// as far as its corners reach (<c>Prism::eye</c>, <c>Prism::placed</c>, <c>Prism::map</c>); a face
/// seen square-on as bright as it is, edge-on 0.3 of that with light (<c>Prism::faces</c>). The
/// physical px of the output: OUTPUT_WIDTH and OUTPUT_HEIGHT.
/// </summary>
public sealed class CubeFrame : OverviewFrame<CubeOutputs>
{
    /// <inheritdoc/>
    protected override void Frame(ref CubeOutputs o, in OverviewFrameInput i)
    {
        // A row of one group (the contract has no least count: today's cube does not open on
        // it) is a two-face prism's face 0, not the degenerate prism of one face.
        double faces = Math.Max(i.Count, 2.0);
        double w = i.OutputWidth / 2.0;
        double h = i.OutputHeight / 2.0;
        // Prism::apothem: two faces lie back to back on the axis.
        double a = faces == 2.0 ? 0.0 : w / Math.Tan(Math.PI / faces);
        double reach = Math.Sqrt(a * a + w * w + h * h) - a;
        double eye = Math.Max(h / Math.Tan(Cube.FieldOfView / 2.0), 1.5 * reach);
        double zoom = SimulationMath.Clamp(i.Config("effects.cube.zoom") + i.Wheel, -Cube.OpenBack, Cube.MaxZoom);
        double back = Math.Max(i.Open * (Cube.OpenBack + zoom), 0.0) * h;
        double angle = i.Index * (2.0 * Math.PI / faces) + i.DragX;
        double tilt = -i.DragY * i.Open;
        double c = Math.Cos(angle);
        double s = Math.Sin(angle);
        double ct = Math.Cos(tilt);
        double st = Math.Sin(tilt);
        // The rows of the turn, then the tilt (rotation_y, then rotation_x).
        double r00 = c, r02 = s;
        double r10 = st * s, r11 = ct, r12 = -st * c;
        double r20 = -ct * s, r21 = st, r22 = ct * c;
        // Where the face's corner (0, 0) goes: moved by (−w, −h, a), turned, back by a and `back`.
        double d0 = -r00 * w + r02 * a;
        double d1 = -r10 * w - r11 * h + r12 * a;
        double d2 = -r20 * w - r21 * h + r22 * a - a - back;
        // The perspective's w row, then the move of the eye's axis to the output's middle.
        double w0 = -r20 / eye;
        double w1 = -r21 / eye;
        double w2 = 1.0 - d2 / eye;
        o.Face.M11 = (r00 + w * w0) * 2.0 * w;
        o.Face.M12 = w * w1 * 2.0 * h;
        o.Face.M13 = d0 + w * w2;
        o.Face.M21 = (r10 + h * w0) * 2.0 * w;
        o.Face.M22 = (r11 + h * w1) * 2.0 * h;
        o.Face.M23 = d1 + h * w2;
        o.Face.M31 = w0 * 2.0 * w;
        o.Face.M32 = w1 * 2.0 * h;
        o.Face.M33 = w2;
        // The face's middle and its normal in the eye's space; the cosine towards the eye.
        double mx = r02 * a;
        double my = r12 * a;
        double mz = r22 * a - a - back;
        double tx = -mx;
        double ty = -my;
        double tz = eye - mz;
        double facing = (r02 * tx + r12 * ty + r22 * tz) / Math.Sqrt(tx * tx + ty * ty + tz * tz);
        o.Light.Brightness = i.Config("effects.cube.light") > 0.5 ? Cube.Ambient + (1.0 - Cube.Ambient) * Math.Min(facing, 1.0) : 1.0;
        o.Light.Alpha = 1;
        o.Depth = -mz;
    }
}

/// <summary>
/// kokeWM's cube, the default package's (O4; today's <c>app/overview/cube.rs</c>, Wayfire's cube,
/// its values in config.toml's <c>[effects.cube]</c>): Alt, Ctrl and the left
/// button over an output open the groups of its row on a cube's faces, from the group shown; it
/// moves back over <c>opening</c>; while the button is down a logical px across turns it by
/// <c>speed_spin_horiz</c> and down tilts it by <c>speed_spin_vert</c> (within ±45°), the wheel moves
/// it back or forward by <c>speed_zoom</c>; letting go turns it to the face nearest the front and
/// asks for that face's group (CUBE; the group shown asks nothing), and it comes forward over
/// <c>opening</c>, gone once the policy answered. Its faces show their groups' panels, the
/// switch under it does not slide, <c>background</c> is behind it. Every value by its config symbol.
/// kokeWM draws <c>skydome_texture</c> over the background of a mode whose faces are this one's,
/// and bends those faces as <c>deform</c> has them.
/// </summary>
public static class Cube
{
    /// <summary>The eye's vertical field of view.</summary>
    public const double FieldOfView = Math.PI / 4.0;

    /// <summary>How far back an open cube stands beyond its zoom, in half-heights of the output.</summary>
    public const double OpenBack = 1.5;

    /// <summary>The farthest zoom (today's wheel clamps the zoom at −<see cref="OpenBack"/> and this).</summary>
    public const double MaxZoom = 10.0;

    /// <summary>How far it tilts up or down.</summary>
    public const double MaxTilt = Math.PI / 4.0;

    /// <summary>The brightness of a face seen edge-on, with light.</summary>
    public const double Ambient = 0.3;

    /// <summary>config.toml's <c>effects.cube.zoom</c> by default: the wheel's own range is the zoom's less it.</summary>
    const double DefaultZoom = 0.1;

    /// <summary>config.toml's <c>effects.cube.opening</c> by default: 350 ms of Wayfire's circle.</summary>
    public static UiAnimation Opening { get; } = new UiAnimation.Timed(TimeSpan.FromMilliseconds(350), Curve.WayfireCircle);

    /// <summary>A new cube of the default package's mark.</summary>
    public static OverviewMode Mode() => new()
    {
        Entry = new OverviewEntry.Pointer("Alt+Ctrl", 0x110),
        Source = OverviewSource.GroupRow,
        Frame = new CubeFrame(),
        Nodes = [new OverviewNode(OverviewView.Group, "Face") { ForEach = true, Tint = "Light", Depth = "Depth", Panels = true }],
        Closing = OverviewClosing.AfterMotionAndAnswer,
        ShowsGroupSwitch = true,
        GroupCause = GroupSwitchCause.Cube,
        Background = new UiColor(0x1a1a_1aff),
        BackgroundFromConfig = "effects.cube.background",
        OpenAnimation = Opening,
        OpenAnimationFromConfig = "effects.cube.opening",
        Drag = new OverviewDrag(0.02)
        {
            ScaleY = 0.02,
            ScaleXFromConfig = "effects.cube.speed_spin_horiz",
            ScaleYFromConfig = "effects.cube.speed_spin_vert",
            MinY = -MaxTilt,
            MaxY = MaxTilt,
            Pages = new OverviewPaging(2 * Math.PI) { Reversed = true },
            SnapAnimation = Opening,
            SnapAnimationFromConfig = "effects.cube.opening",
            OnRelease = new OverviewAction.ShowGroup(),
        },
        Wheel = new OverviewWheel(0.07) { StepFromConfig = "effects.cube.speed_zoom", Min = -OpenBack - DefaultZoom, Max = MaxZoom - DefaultZoom },
        DefaultPackage = true,
    };
}
