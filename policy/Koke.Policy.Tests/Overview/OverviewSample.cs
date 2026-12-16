// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using System.Reflection;
using BindingFlags = System.Reflection.BindingFlags;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Sdk.Simulations;
using Koke.Policy.Tests.Simulations;

namespace Koke.Policy.Tests.Overview;

/// <summary>
/// O1's overview sample: four small modes over the frame programs of
/// <c>Samples/Overview/SampleFrames.cs</c>, one per source kind, between them every closing kind,
/// a key and a pointer entry, a drag with pages and one with a snap, a wheel, mode and item
/// values, a Custom action, config paths over the background, the motions, the drag's scales and
/// the wheel's step. Not the default package's modes (O4). <see cref="Reference"/> runs a mode's
/// frame program and targets as C# on fixed inputs (the reference kokeWM's KIR1 is held to).
/// </summary>
static class OverviewSample
{
    /// <summary>The overview symbols by the names the fixtures and koke-ir's golden give them, in the contract's order.</summary>
    public static readonly string[] Symbols =
    [
        "open", "index", "count", "choice", "choice_motion", "drag_x", "drag_y", "wheel", "output_width", "output_height",
        "item_left", "item_top", "item_right", "item_bottom", "rows", "columns",
    ];

    static readonly UiAnimation Smooth = new UiAnimation.Spring(0.5f, 1);

    public static async Task<IReadOnlyList<OverviewMode>> ModesAsync(CompilerFixture shared)
    {
        var translated = await Translated.CompileAsync(shared, Samples.Text("Overview/SampleFrames"));
        return Modes(translated);
    }

    public static IReadOnlyList<OverviewMode> Modes(Translated translated) =>
    [
        new OverviewMode
        {
            Entry = new OverviewEntry.Key("Super+E") { ConfigAction = "expo" },
            Source = OverviewSource.GroupGrid,
            Frame = translated.Frame("Samples.GridFrame"),
            Nodes = [new OverviewNode(OverviewView.Group, "Tile") { ForEach = true, Tint = "Light", Panels = true }],
            Closing = OverviewClosing.AfterMotionAndAnswer,
            GroupCause = GroupSwitchCause.Expo,
            PointerChooses = true,
            BackgroundFromConfig = "effects.cube.background",
            Inputs =
            [
                new(new OverviewTrigger.Key("Return"), new OverviewAction.ShowGroup()),
                new(new OverviewTrigger.Click(0), new OverviewAction.ShowUnderPointer()),
                new(new OverviewTrigger.Key("Escape"), new OverviewAction.Close()),
                new(new OverviewTrigger.Key("Right"), new OverviewAction.Step(1)),
                new(new OverviewTrigger.Key("Left"), new OverviewAction.Step(-1)),
                new(new OverviewTrigger.Key("1"), new OverviewAction.Number(1)),
                new(new OverviewTrigger.Key("Up"), new OverviewAction.Direction(SnapEdge.Top)),
            ],
            ModeValues = [new OverviewValue(s => s.Open * 0.9 + 0.1, Smooth) { Precision = EffectPrecision.Scale }],
            ItemValues = [new OverviewValue(s => Sym.Select(s.Index == s.Choice, 1.0, 0.6), new UiAnimation.Timed(TimeSpan.FromMilliseconds(150), null))],
        },
        new OverviewMode
        {
            Entry = new OverviewEntry.Pointer("Alt+Ctrl", 0x110),
            Source = OverviewSource.GroupRow,
            Frame = translated.Frame("Samples.RowFrame"),
            Nodes = [new OverviewNode(OverviewView.Group, "Face") { ForEach = true, Tint = "Light", Depth = "Depth", Panels = true }],
            Closing = OverviewClosing.AfterMotionAndAnswer,
            ShowsGroupSwitch = true,
            GroupCause = GroupSwitchCause.Cube,
            Background = new UiColor(0x1020_30ff),
            BackgroundFromConfig = "effects.cube.background",
            OpenAnimation = new UiAnimation.Timed(TimeSpan.FromMilliseconds(350), Curve.WayfireCircle),
            OpenAnimationFromConfig = "effects.cube.opening",
            Drag = new OverviewDrag(0.005)
            {
                ScaleY = 0.004,
                ScaleXFromConfig = "effects.cube.speed_spin_horiz",
                ScaleYFromConfig = "effects.cube.speed_spin_vert",
                MinY = -Math.PI / 4,
                MaxY = Math.PI / 4,
                Pages = new OverviewPaging(2 * Math.PI) { Reversed = true },
                SnapAnimationFromConfig = "effects.cube.opening",
                OnRelease = new OverviewAction.ShowGroup(),
            },
            Wheel = new OverviewWheel(0.1) { StepFromConfig = "effects.cube.speed_zoom", Min = -0.5, Max = 1 },
            Inputs = [new(new OverviewTrigger.Key("Escape"), new OverviewAction.Close())],
        },
        new OverviewMode
        {
            Entry = new OverviewEntry.Key("Alt+Tab") { ConfigAction = "switcher" },
            Source = OverviewSource.OutputWindows,
            Frame = translated.Frame("Samples.CardsFrame"),
            Nodes = [new OverviewNode(OverviewView.Window, "Card") { ForEach = true, Tint = "Light" }],
            HoldsModifiers = true,
            WindowSource = ActivationSource.Switcher,
            Inputs =
            [
                new(new OverviewTrigger.Release(), new OverviewAction.ShowWindow()),
                new(new OverviewTrigger.Key("Tab"), new OverviewAction.Step(1)),
                new(new OverviewTrigger.Key("Shift+Tab"), new OverviewAction.Step(-1)),
                new(new OverviewTrigger.Key("Delete"), new OverviewAction.Custom(1)),
                new(new OverviewTrigger.Click(0), new OverviewAction.ShowWindow()),
            ],
            Drag = new OverviewDrag(1) { Snap = 220, SnapAnimation = OverviewDrag.ReleaseSpring() },
            ItemValues = [new OverviewValue(s => Sym.Select(s.Index == s.Choice, 1.0, 0.7), Smooth)],
        },
        new OverviewMode
        {
            Entry = new OverviewEntry.Key("Alt+Escape") { ConfigAction = "fast-switcher", Flags = new Koke.Policy.Sdk.BindingFlags { Repeat = true } },
            Source = OverviewSource.ShownOutputWindows,
            Frame = translated.Frame("Samples.InPlaceFrame"),
            Nodes = [new OverviewNode(OverviewView.WindowsInPlace, "Whole") { Tint = "Light" }],
            Closing = OverviewClosing.AtOnce,
            HoldsModifiers = true,
            WindowSource = ActivationSource.Switcher,
            OpenAnimation = new UiAnimation.None(),
            Inputs =
            [
                new(new OverviewTrigger.Release(), new OverviewAction.ShowWindow()),
                new(new OverviewTrigger.Key("Escape"), new OverviewAction.Custom(2)),
            ],
        },
    ];

    /// <summary>Fixed inputs of a run: every symbol, two values of each kind, the config values the sample reads.</summary>
    public sealed record Inputs(double[] Symbols, double[] ModeValues, double[] ItemValues, IReadOnlyDictionary<string, double> Config)
    {
        public double Of(string name) => name switch
        {
            _ when Array.IndexOf(OverviewSample.Symbols, name) is int at and >= 0 => Symbols[at],
            _ when name.StartsWith("config:", StringComparison.Ordinal) => Config[name["config:".Length..]],
            _ => throw new ArgumentOutOfRangeException(nameof(name), name, "no input of the sample"),
        };
    }

    /// <summary>Two sets of inputs: half open on the third of five items, and fully open turned and zoomed.</summary>
    public static readonly Inputs[] Runs =
    [
        new([0.5, 2, 5, 1, 1.25, 0.3, -0.2, 0.25, 1920, 1080, 100, 50, 900, 650, 2, 3], [0.55, 0.8], [0.6, 1], new Dictionary<string, double>
        {
            ["effects.cube.zoom"] = 0.8,
            ["effects.cube.light"] = 1,
        }),
        new([1, 4, 6, 4, 3.5, -1.7, 0.6, -0.4, 2560, 1440, -300, 0, 500, 1200, 3, 3], [1, 0.5], [1, 0.25], new Dictionary<string, double>
        {
            ["effects.cube.zoom"] = 1.1,
            ["effects.cube.light"] = 0,
        }),
    ];

    /// <summary>The name an input of a program has in the fixtures (a symbol's, <c>value:N</c>, <c>config:PATH</c>).</summary>
    public static string NameOf(IrInput input) => input switch
    {
        IrInput.Overview o => Symbols[(int)o.Symbol - 1],
        IrInput.OverviewValue v => $"value:{v.Place}",
        IrInput.Config c => "config:" + c.Path,
        _ => throw new ArgumentOutOfRangeException(nameof(input), input, "no overview input"),
    };

    /// <summary>A run's value of a declaration's input (its driven values by place: the mode's, then the item's).</summary>
    public static double ValueOf(Inputs run, IrInput input, int modeValues) => input switch
    {
        IrInput.OverviewValue { Place: var p } => p < modeValues ? run.ModeValues[p] : run.ItemValues[(int)p - modeValues],
        _ => run.Of(NameOf(input)),
    };

    /// <summary>The C# frame program's outputs on <paramref name="run"/>, in its program's output order.</summary>
    public static double[] Reference(OverviewFrame frame, Inputs run, int modeValues, int itemValues)
    {
        var input = new OverviewFrameInput
        {
            Open = run.Symbols[0],
            Index = run.Symbols[1],
            Count = run.Symbols[2],
            Choice = run.Symbols[3],
            ChoiceMotion = run.Symbols[4],
            DragX = run.Symbols[5],
            DragY = run.Symbols[6],
            Wheel = run.Symbols[7],
            OutputWidth = run.Symbols[8],
            OutputHeight = run.Symbols[9],
            Item = new Edges(run.Symbols[10], run.Symbols[11], run.Symbols[12], run.Symbols[13]),
            Rows = run.Symbols[14],
            Columns = run.Symbols[15],
            ConfigValues = run.Config,
            ModeValues = run.ModeValues[..modeValues],
            ItemValues = run.ItemValues[..itemValues],
        };
        var baseType = frame.GetType().BaseType!;
        var output = baseType.GetMethod("Run", BindingFlags.Instance | BindingFlags.NonPublic)!.Invoke(frame, [input])!;
        return [.. frame.Program.Outputs.Select(name => Lane(output, name))];
    }

    /// <summary>A driven value's target on <paramref name="run"/>, as C# computes it (the SDK's evaluating encoder).</summary>
    public static double Target(OverviewValue value, Inputs run)
    {
        var builder = IrBuilder.Evaluating(leaf => leaf switch
        {
            OverviewLeaf { Symbol: { } symbol } => run.Symbols[(int)symbol - 1],
            OverviewLeaf { Extra: OverviewExtra.Config c } => run.Config[c.Path],
            _ => throw new ArgumentOutOfRangeException(nameof(leaf)),
        });
        var target = IrBuilder.Recording(builder, () => value.Target(new OverviewSymbols()));
        Assert.True(builder.IsConstant(target.In(builder), out long bits), "an evaluated target is a constant");
        return BitConverter.Int64BitsToDouble(bits);
    }

    static double Lane(object value, string path)
    {
        object current = value;
        foreach (var name in path.Split('.'))
            current = current.GetType().GetField(name, BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic)!.GetValue(current)!;
        return (double)current;
    }

    /// <summary>The shortest decimal that reads back exactly.</summary>
    public static string Number(double value) => value switch
    {
        double.NaN => "nan",
        double.PositiveInfinity => "inf",
        double.NegativeInfinity => "-inf",
        _ => value.ToString("R", CultureInfo.InvariantCulture),
    };
}
