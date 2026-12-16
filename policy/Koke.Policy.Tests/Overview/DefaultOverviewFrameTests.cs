// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Defaults;
using Koke.Policy.Sdk.Overview;
using static Koke.Policy.Tests.Overview.TodaysOverview;

namespace Koke.Policy.Tests.Overview;

/// <summary>
/// The default package's modes' frames at fixed times against today's Rust modes' numbers
/// (<see cref="TodaysOverview"/>, each written from the function it cites): the frame program's
/// C# (the reference its translated KIR1 is held to bit for bit by kokeWM's tests over the
/// fixture overview-default) on the symbols and driven values kokeWM gives at that time, and the
/// driven values' targets as the SDK records them.
/// </summary>
public class DefaultOverviewFrameTests
{
    /// <summary>What kokeWM gives a frame (the freeze table 1.4's OverviewSymbol), by name.</summary>
    sealed record Given
    {
        public double Open, Index, Count, Choice, ChoiceMotion, DragX, DragY, Wheel, OutputWidth, OutputHeight, Left, Top, Right, Bottom, Rows = 1, Columns = 1;

        public double[] Symbols => [Open, Index, Count, Choice, ChoiceMotion, DragX, DragY, Wheel, OutputWidth, OutputHeight, Left, Top, Right, Bottom, Rows, Columns];
    }

    static Dictionary<string, double> Run(OverviewMode mode, Given given, double[] modeValues, double[] itemValues, Dictionary<string, double>? config = null)
    {
        var run = new OverviewSample.Inputs(given.Symbols, modeValues, itemValues, config ?? []);
        var outputs = OverviewSample.Reference(mode.Frame, run, mode.ModeValues.Count, mode.ItemValues.Count);
        return mode.Frame.Program.Outputs.Zip(outputs).ToDictionary(p => p.First, p => p.Second);
    }

    static double[] Homography(Dictionary<string, double> outputs, string field) =>
        [.. new[] { "M11", "M12", "M13", "M21", "M22", "M23", "M31", "M32", "M33" }.Select(lane => outputs[$"{field}.{lane}"])];

    static double Target(OverviewValue value, Given given, Dictionary<string, double>? config = null) =>
        OverviewSample.Target(value, new OverviewSample.Inputs(given.Symbols, [], [], config ?? []));

    // A homography is up to a factor: both are brought to M33 = 1 before the comparison.
    static void Near(double[] want, double[] got, double tolerance = 1e-9)
    {
        Assert.Equal(9, got.Length);
        double[] w = [.. want.Select(v => v / want[8])], g = [.. got.Select(v => v / got[8])];
        for (int k = 0; k < 9; k++)
            Assert.True(Math.Abs(w[k] - g[k]) <= tolerance * Math.Max(1, Math.Abs(w[k])), $"M{k / 3 + 1}{k % 3 + 1}: want {w[k]}, got {g[k]} ({string.Join(", ", g)})");
    }

    static void Near(double want, double got, double tolerance = 1e-9) =>
        Assert.True(Math.Abs(want - got) <= tolerance * Math.Max(1, Math.Abs(want)), $"want {want}, got {got}");

    // --- expo.rs: Layout::new, Layout::view, Layout::onto_tile; Expo::open, select, close_into, look. ---

    /// <summary>Wayfire's 4x3 grid on a 1920x1080 output at scale 1 and 1.5: each tile at 0 ms (the tile shown fills the output), 150 ms (circle(0.5) of the 300 ms zoom) and 300 ms (the grid whole), from the shown cell (1, 1).</summary>
    [Theory]
    [InlineData(1.0)]
    [InlineData(1.5)]
    public void TheExposTilesAreTodaysAtFixedTimes(double scale)
    {
        var expo = Expo.Mode();
        var layout = ExpoLayout.Of(1920, 1080, 4, 3);
        var shown = layout.Middle(1, 1);
        foreach (double ms in new[] { 0.0, 150.0, 300.0 })
        {
            double zoom = Circle(ms / 300.0);
            for (int index = 0; index < 12; index++)
            {
                var given = new Given { Open = zoom, Index = index, Count = 12, Choice = 5, ChoiceMotion = 5, OutputWidth = 1920 * scale, OutputHeight = 1080 * scale, Right = 1920, Bottom = 1080, Rows = 3, Columns = 4 };
                var outputs = Run(expo, given, [shown.X, shown.Y], [index == 5 ? 1 : 0.7]);
                Near(layout.UnitSquare(index % 4, index / 4, zoom, shown, scale), Homography(outputs, "Tile"));
                Near(index == 5 ? 1 : 0.7, outputs["Light.Brightness"]);
                Near(1, outputs["Light.Alpha"]);
            }
        }
        var first = Run(expo, new Given { Open = 0, Index = 5, Count = 12, Choice = 5, OutputWidth = 1920 * scale, OutputHeight = 1080 * scale, Right = 1920, Bottom = 1080, Rows = 3, Columns = 4 }, [shown.X, shown.Y], [1]);
        Near([1920 * scale, 0, 0, 0, 1080 * scale, 0, 0, 0, 1], Homography(first, "Tile"));
    }

    /// <summary>Closing into cell (2, 1) 100 ms after the choice: today's zoom and focus (both 300 ms circle from the shown cell) at circle(1/3), as the driven focus has them.</summary>
    [Fact]
    public void TheExpoClosesIntoTheTileChosenAsToday()
    {
        var expo = Expo.Mode();
        var layout = ExpoLayout.Of(2560, 1440, 4, 3);
        var (shown, chosen) = (layout.Middle(1, 1), layout.Middle(2, 1));
        double c = Circle(100.0 / 300.0);
        var focus = (X: shown.X + (chosen.X - shown.X) * c, Y: shown.Y + (chosen.Y - shown.Y) * c);
        var given = new Given { Open = 1 - c, Index = 6, Count = 12, Choice = 6, OutputWidth = 2560, OutputHeight = 1440, Right = 2560, Bottom = 1440, Rows = 3, Columns = 4 };
        var outputs = Run(expo, given, [focus.X, focus.Y], [1]);
        Near(layout.UnitSquare(2, 1, 1 - c, focus, 1), Homography(outputs, "Tile"));
        var end = Run(expo, given with { Open = 0 }, [chosen.X, chosen.Y], [1]);
        Near([2560, 0, 0, 0, 1440, 0, 0, 0, 1], Homography(end, "Tile"));
    }

    /// <summary>
    /// The driven values: a tile's light heads for 1 when chosen, else 0.7 (Expo::select); the
    /// focus heads for the chosen tile's middle while the expo opens or closes (Expo::open,
    /// Expo::close_into) and keeps where it heads while it is fully open (NaN: today's focus
    /// moves only when it closes).
    /// </summary>
    [Fact]
    public void TheExposDrivenValuesAreTodaysTargets()
    {
        var expo = Expo.Mode();
        var layout = ExpoLayout.Of(1920, 1080, 4, 3);
        var given = new Given { Open = 0.4, Index = 7, Count = 12, Choice = 7, OutputWidth = 2880, OutputHeight = 1620, Right = 1920, Bottom = 1080, Rows = 3, Columns = 4 };
        Assert.Equal(1.0, Target(expo.ItemValues[0], given));
        Assert.Equal(0.7, Target(expo.ItemValues[0], given with { Index = 2 }));
        var middle = layout.Middle(3, 1);
        Near(middle.X, Target(expo.ModeValues[0], given));
        Near(middle.Y, Target(expo.ModeValues[1], given));
        Assert.True(double.IsNaN(Target(expo.ModeValues[0], given with { Open = 1 })));
        Assert.True(double.IsNaN(Target(expo.ModeValues[1], given with { Open = 1 })));
    }

    // --- cube.rs and prism.rs: Prism::map, Prism::faces, Prism::nearest; Cube::pose. ---

    static readonly Dictionary<string, double> CubeConfig = new() { ["effects.cube.zoom"] = 0.1, ["effects.cube.light"] = 1 };

    static Given CubeGiven(double width, double height, int faces) =>
        new() { Count = faces, OutputWidth = width, OutputHeight = height, Right = width / 2, Bottom = height / 2, Columns = faces };

    /// <summary>
    /// A 4-face cube on a 3840x2160 output: at 0 ms the face shown fills the output; opened
    /// (350 ms circle) it stands OPEN_BACK + zoom back; turned and tilted by the drag (spin
    /// 0.7, tilt −0.2: a drag of 35 px right and 10 px down at 0.02); each face's map, light
    /// (0.3 edge-on) and depth (the middle's z) as Prism::map and Prism::faces have them.
    /// </summary>
    [Theory]
    [InlineData(4, 3840.0, 2160.0)]
    [InlineData(3, 2560.0, 1440.0)]
    [InlineData(2, 1920.0, 1080.0)]
    [InlineData(6, 1920.0, 1200.0)]
    public void TheCubesFacesAreTodaysAtFixedTimes(int faces, double width, double height)
    {
        var cube = Cube.Mode();
        var prism = new Prism(faces, width, height);
        var rest = Run(cube, CubeGiven(width, height, faces), [], [], CubeConfig);
        Near([width, 0, 0, 0, height, 0, 0, 0, 1], Homography(rest, "Face"));
        Near(1, rest["Light.Brightness"]);
        foreach (var (ms, spin, dragY) in new[] { (175.0, 0.0, 0.0), (350.0, 0.7, 0.2), (350.0, -2.4, -0.6) })
        {
            double open = Circle(ms / 350.0);
            double tilt = Math.Clamp(-dragY, -Prism.MaxTilt, Prism.MaxTilt);
            double back = open * (Prism.OpenBack + 0.1);
            for (int index = 0; index < faces; index++)
            {
                var given = CubeGiven(width, height, faces) with { Open = open, Index = index, DragX = spin, DragY = dragY };
                var outputs = Run(cube, given, [], [], CubeConfig);
                var (facing, middleZ) = prism.Facing(index, spin, tilt, back);
                if (facing <= 1e-6) continue;
                Near(prism.UnitSquare(index, spin, tilt, back), Homography(outputs, "Face"));
                Near(Prism.Brightness(facing, light: true), outputs["Light.Brightness"]);
                Near(-middleZ, outputs["Depth"]);
                Near(1, outputs["Light.Alpha"]);
                var dark = Run(cube, given, [], [], new() { ["effects.cube.zoom"] = 0.1, ["effects.cube.light"] = 0 });
                Near(1, dark["Light.Brightness"]);
            }
        }
    }

    /// <summary>
    /// Released at spin 1 on 4 faces: Prism::nearest turns it to face 3 (spin π/2) and
    /// Cube::pose closes it from the pose at the release to (π/2, 0, 0) along the 350 ms circle;
    /// at 175 ms the snap (DRAG_X), OPEN (1 − c) and the tilt (−DRAG_Y · OPEN) give today's pose.
    /// A wheel of −0.5 (today's zoom 0.1 − 0.5) stands it back by OPEN_BACK − 0.4.
    /// </summary>
    [Fact]
    public void TheCubeClosesToTheNearestFaceAsToday()
    {
        var cube = Cube.Mode();
        var prism = new Prism(4, 3840, 2160);
        var (face, toSpin) = prism.Nearest(1.0);
        Assert.Equal((3, Math.PI / 2), (face, toSpin));
        double c = Circle(175.0 / 350.0);
        var from = (Spin: 1.0, Tilt: -0.2, Back: Prism.OpenBack + 0.1 - 0.5);
        var pose = (Spin: from.Spin + (toSpin - from.Spin) * c, Tilt: from.Tilt * (1 - c), Back: from.Back * (1 - c));
        for (int index = 0; index < 4; index++)
        {
            var given = CubeGiven(3840, 2160, 4) with { Open = 1 - c, Index = index, DragX = pose.Spin, DragY = 0.2, Wheel = -0.5 };
            var outputs = Run(cube, given, [], [], CubeConfig);
            if (prism.Facing(index, pose.Spin, pose.Tilt, pose.Back).Facing <= 1e-6) continue;
            Near(prism.UnitSquare(index, pose.Spin, pose.Tilt, pose.Back), Homography(outputs, "Face"));
        }
    }

    /// <summary>
    /// A row of one group (C4: the contract has no least count of items, so the default cube
    /// opens on it where today's does not): its face is a two-face prism's face 0 (apothem 0),
    /// at rest, opening, turned and tilted, never the degenerate prism of one face.
    /// </summary>
    [Fact]
    public void ARowOfOneGroupIsTheFaceOfATwoFacePrism()
    {
        var cube = Cube.Mode();
        foreach (var (open, spin, dragY) in new[] { (0.0, 0.0, 0.0), (0.5, 0.3, 0.2), (1.0, -2.0, -0.6), (1.0, 1.0, 0.1) })
        {
            var one = Run(cube, CubeGiven(1920, 1080, 1) with { Open = open, DragX = spin, DragY = dragY }, [], [], CubeConfig);
            var two = Run(cube, CubeGiven(1920, 1080, 2) with { Open = open, DragX = spin, DragY = dragY }, [], [], CubeConfig);
            foreach (var (name, value) in two)
                Near(value, one[name]);
        }
    }

    // --- switcher.rs: Row::place, Row::look; switcher_scene's light and order. ---

    /// <summary>
    /// switcher.rs' test output (2000x1000 logical) at scale 1 and 2: a wide window (1200x400)
    /// in the middle box fits 600x200; a small one is never larger; the row at scroll 1.4
    /// (sliding); faded in to circle(0.5) at 250 ms of 500; the chosen window bright, the
    /// others at 0.7; the chosen one in front, then by distance, the lower first.
    /// </summary>
    [Theory]
    [InlineData(1.0)]
    [InlineData(2.0)]
    public void TheSwitchersCardsAreTodaysAtFixedTimes(double scale)
    {
        var switcher = Switcher.Mode();
        double presence = Circle(250.0 / 500.0);
        (double W, double H)[] windows = [(100, 50), (1200, 400), (800, 900), (3000, 200), (0.5, 600)];
        foreach (double scroll in new[] { 1.0, 1.4 })
        {
            for (int index = 0; index < windows.Length; index++)
            {
                var (w, h) = windows[index];
                var given = new Given { Open = presence, Index = index, Count = 5, Choice = 1, ChoiceMotion = 1, OutputWidth = 2000 * scale, OutputHeight = 1000 * scale, Left = 300, Top = 20, Right = 300 + w, Bottom = 20 + h };
                var outputs = Run(switcher, given with { ChoiceMotion = scroll }, [2000, 1000], []);
                Near(SwitcherPlace(2000, 1000, index, w, h, scroll, scale), Homography(outputs, "Card"));
                Near(index == 1 ? 1 : 0.7, outputs["Light.Brightness"]);
                Near(presence, outputs["Light.Alpha"]);
            }
        }
        var wide = Run(switcher, new Given { Open = 1, Index = 1, Count = 5, Choice = 1, ChoiceMotion = 1, OutputWidth = 2000, OutputHeight = 1000, Left = 200, Top = 100, Right = 1400, Bottom = 500 }, [2000, 1000], []);
        Near([600, 0, 700, 0, 200, 400, 0, 0, 1], Homography(wide, "Card"));
        double Depth(int index, int choice) => Run(switcher, new Given { Open = 1, Index = index, Count = 5, Choice = choice, ChoiceMotion = choice, OutputWidth = 2000, OutputHeight = 1000, Right = 100, Bottom = 100 }, [2000, 1000], [])["Depth"];
        int[] order = [.. Enumerable.Range(0, 5).OrderBy(i => Depth(i, 2))];
        Assert.Equal([2, 1, 3, 0, 4], order);
    }

    /// <summary>The output's logical size rides along (the frame's scale); the row is kokeWM's CHOICE_MOTION (Row::slide_to over the open animation, and Row::close_up when windows at or before the chosen one go).</summary>
    [Fact]
    public void TheSwitchersDrivenValuesAreTheOutputsLogicalSize()
    {
        var switcher = Switcher.Mode();
        var given = new Given { Open = 1, Choice = 3, Count = 5, OutputWidth = 3000, OutputHeight = 1500, Right = 2000, Bottom = 1000 };
        Assert.Equal([2000.0, 1000], switcher.ModeValues.Select(v => Target(v, given)));
    }

    // --- fast_switcher.rs: fast_switcher_in_place (the chosen in front as it is, the round's others at 0.7). ---

    [Fact]
    public void TheFastSwitchersWindowsStayWhereTheyAreTheChosenWhole()
    {
        var fast = FastSwitcher.Mode();
        foreach (int index in new[] { 0, 2 })
        {
            var given = new Given { Open = 1, Index = index, Count = 3, Choice = 2, OutputWidth = 2400, OutputHeight = 1350, Left = 100, Top = 40, Right = 900, Bottom = 640 };
            var outputs = Run(fast, given, [1920], []);
            Near([800 * 1.25, 0, 100 * 1.25, 0, 600 * 1.25, 40 * 1.25, 0, 0, 1], Homography(outputs, "Window"));
            Near(index == 2 ? 1 : 0.7, outputs["Light.Alpha"]);
            Near(1, outputs["Light.Brightness"]);
        }
        Assert.Equal(1920.0, Target(fast.ModeValues[0], new Given { OutputWidth = 2400, OutputHeight = 1350, Right = 1920, Bottom = 1080 }));
    }
}
