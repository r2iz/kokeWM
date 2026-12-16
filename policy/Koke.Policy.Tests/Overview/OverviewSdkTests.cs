// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Tests.Simulations;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Overview;

/// <summary>
/// The SDK's overview modes (stage 4; m7-plan 4.6, the freeze table 1.4): a mode declares each of
/// 1.4's parts; its frame program is translated and runs in KIR1 as its C# does, bit for bit; the
/// SDK refuses what is past the caps it can see; the modes go to a connection of stage 4 alone;
/// a Custom action's event carries its instance and request back in the answer unchanged.
/// </summary>
public class OverviewSdkTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    static PolicyContext Context(uint version, TextWriter? log = null) => new() { ProtocolVersion = version, Log = log ?? TextWriter.Null };

    static IReadOnlyList<Command> Opening(IPolicy policy) => policy.Connected(new World());

    static W.DeclareOverview Wired(OverviewMode mode, uint id = 1) =>
        WireMapping.ToWire(new Command.DeclareOverview(new OverviewModeId(id), OverviewDeclaration.Of(mode))).DeclareOverview;

    [Fact]
    public async Task EachFrameProgramRunsInKir1AsItsCSharpBitForBit()
    {
        foreach (var mode in await OverviewSample.ModesAsync(shared))
        {
            var decl = OverviewDeclaration.Of(mode);
            foreach (var run in OverviewSample.Runs)
            {
                var want = OverviewSample.Reference(mode.Frame, run, mode.ModeValues.Count, mode.ItemValues.Count);
                var slots = new double[decl.Outputs.Count];
                Kir1State.Run(decl.Frame.Code, slots, [.. decl.Frame.Inputs.Select(i => OverviewSample.ValueOf(run, i, mode.ModeValues.Count))]);
                Assert.Equal(want.Select(BitConverter.DoubleToInt64Bits), slots.Select(BitConverter.DoubleToInt64Bits));
            }
        }
    }

    [Fact]
    public async Task EachTargetRunsInKir1AsItsCSharp()
    {
        foreach (var mode in await OverviewSample.ModesAsync(shared))
        {
            var decl = OverviewDeclaration.Of(mode);
            var values = mode.ModeValues.Concat(mode.ItemValues).ToList();
            var decls = decl.ModeValues.Concat(decl.ItemValues).ToList();
            foreach (var run in OverviewSample.Runs)
            {
                for (int v = 0; v < values.Count; v++)
                {
                    var slot = new double[1];
                    Kir1State.Run(decls[v].Target.Code, slot, [.. decls[v].Target.Inputs.Select(i => OverviewSample.ValueOf(run, i, 0))]);
                    Assert.Equal(BitConverter.DoubleToInt64Bits(OverviewSample.Target(values[v], run)), BitConverter.DoubleToInt64Bits(slot[0]));
                }
            }
        }
    }

    /// <summary>Each part of the freeze table 1.4 a mode can say goes on the wire as the mode says it.</summary>
    [Fact]
    public async Task AModeDeclaresEachPartOfTheFreezeTable()
    {
        var modes = await OverviewSample.ModesAsync(shared);
        var grid = Wired(modes[0]);
        Assert.Equal(1u, grid.Id.Value);
        Assert.NotEqual(0u, grid.Revision);
        Assert.Equal(("Super+E", "expo"), (grid.Body.Entry.Key, grid.Body.Entry.ConfigAction));
        Assert.Equal(W.OverviewSource.GroupGrid, grid.Body.Source);
        Assert.Equal(W.OverviewClosing.AfterMotionAndAnswer, grid.Body.Closing);
        Assert.True(grid.Body.PointerChooses);
        var tile = Assert.Single(grid.Body.Nodes);
        Assert.Equal((W.OverviewView.Group, true, 0u, 9u, true, false), (tile.View, tile.ForEach, tile.Transform, tile.Tint, tile.Panels, tile.HasDepth));
        Assert.Equal(
            [W.OverviewAction.KindOneofCase.ShowGroup, W.OverviewAction.KindOneofCase.ShowUnderPointer, W.OverviewAction.KindOneofCase.Close,
             W.OverviewAction.KindOneofCase.Step, W.OverviewAction.KindOneofCase.Step, W.OverviewAction.KindOneofCase.Number, W.OverviewAction.KindOneofCase.Direction],
            grid.Body.Inputs.Select(i => i.Action.KindCase));
        Assert.Equal((0u, W.SnapEdge.Top), (grid.Body.Inputs[1].Click, grid.Body.Inputs[6].Action.Direction));
        Assert.Equal((1, 1), (grid.Body.ModeValues.Count, grid.Body.ItemValues.Count));
        Assert.Equal(W.EffectPrecision.Scale, grid.Body.ModeValues[0].Precision);
        Assert.Contains(grid.Body.Frame.Inputs, i => i.KindCase == W.IrSymbol.KindOneofCase.OverviewValue && i.OverviewValue == 1);
        Assert.Equal("effects.cube.background", grid.Body.BackgroundFromConfig);

        var row = Wired(modes[1], 2);
        Assert.Equal((W.OverviewEntry.KindOneofCase.Pointer, "Alt+Ctrl", 0x110u), (row.Body.Entry.KindCase, row.Body.Entry.Pointer.Modifiers, row.Body.Entry.Pointer.Button));
        Assert.True(row.Body.ShowsGroupSwitch);
        Assert.Equal((W.GroupSwitchCause.Cube, 0x1020_30ffu), (row.Body.GroupCause, row.Body.Background));
        Assert.Equal(11u, row.Body.Nodes[0].Depth);
        var drag = row.Body.Drag;
        Assert.Equal((2 * Math.PI, true), (drag.Pages.Period, drag.Pages.Reversed));
        Assert.Equal(("effects.cube.speed_spin_horiz", "effects.cube.speed_spin_vert", "effects.cube.opening"), (drag.ScaleXFromConfig, drag.ScaleYFromConfig, drag.SnapAnimationFromConfig));
        Assert.Equal((-(float)(Math.PI / 4), (float)(Math.PI / 4)), (drag.MinY, drag.MaxY));
        Assert.Equal(W.UiAnimation.KindOneofCase.Timed, drag.SnapAnimation.KindCase);
        Assert.Equal((350u, 0.544), (drag.SnapAnimation.Timed.DurationMs, drag.SnapAnimation.Timed.Curve.Bezier.Y1));
        Assert.Equal(W.OverviewAction.KindOneofCase.ShowGroup, drag.OnRelease.KindCase);
        Assert.Equal(("effects.cube.speed_zoom", 0.1f, -0.5f, 1f), (row.Body.Wheel.StepFromConfig, row.Body.Wheel.Step, row.Body.Wheel.Min, row.Body.Wheel.Max));
        Assert.Equal("effects.cube.opening", row.Body.OpenAnimationFromConfig);
        Assert.Contains(row.Body.Frame.Inputs, i => i.KindCase == W.IrSymbol.KindOneofCase.Config && i.Config == "effects.cube.zoom");

        var cards = Wired(modes[2], 3);
        Assert.True(cards.Body.HoldsModifiers);
        Assert.Equal(W.ActivationSource.Switcher, cards.Body.WindowSource);
        Assert.Equal(1u, cards.Body.Inputs.Single(i => i.Action.KindCase == W.OverviewAction.KindOneofCase.Custom).Action.Custom);
        Assert.Equal(W.OverviewInput.OnOneofCase.Release, cards.Body.Inputs[0].OnCase);
        Assert.Equal((220f, W.UiAnimation.KindOneofCase.Spring), (cards.Body.Drag.Snap, cards.Body.Drag.SnapAnimation.KindCase));

        var inPlace = Wired(modes[3], 4);
        Assert.Equal((W.OverviewSource.ShownOutputWindows, W.OverviewClosing.AtOnce), (inPlace.Body.Source, inPlace.Body.Closing));
        Assert.Equal(W.OverviewView.WindowsInPlace, inPlace.Body.Nodes[0].View);
        Assert.True(inPlace.Body.Entry.Flags.Repeat);
        Assert.Null(inPlace.Body.Drag);
    }

    [Fact]
    public async Task TheSameModeHasTheSameRevisionAndAnotherAnother()
    {
        var modes = await OverviewSample.ModesAsync(shared);
        Assert.Equal(Wired(modes[0]).Revision, Wired(modes[0]).Revision);
        var culture = System.Globalization.CultureInfo.CurrentCulture;
        uint revision = Wired(modes[1]).Revision;
        try
        {
            // A culture that writes 0.544 as 0,544: the revision is the same.
            var comma = (System.Globalization.CultureInfo)System.Globalization.CultureInfo.InvariantCulture.Clone();
            comma.NumberFormat.NumberDecimalSeparator = ",";
            System.Globalization.CultureInfo.CurrentCulture = comma;
            Assert.Equal(revision, Wired(modes[1]).Revision);
        }
        finally
        {
            System.Globalization.CultureInfo.CurrentCulture = culture;
        }
        Assert.NotEqual(Wired(modes[0]).Revision, Wired(modes[0] with { PointerChooses = false }).Revision);
    }

    static void Refused(OverviewMode mode, string says)
    {
        var e = Assert.Throws<OverviewException>(() => OverviewDeclaration.Of(mode));
        Assert.Contains(says, e.Message);
    }

    /// <summary>The caps the SDK can see before sending, each at and past its value.</summary>
    [Fact]
    public async Task TheSdkRefusesWhatIsPastTheCapsItCanSee()
    {
        var modes = await OverviewSample.ModesAsync(shared);
        var grid = modes[0];
        var node = grid.Nodes[0] with { ForEach = false };
        Assert.NotNull(OverviewDeclaration.Of(grid with { Nodes = [.. Enumerable.Repeat(node, 64)] }));
        Refused(grid with { Nodes = [.. Enumerable.Repeat(node, 65)] }, "65 node templates");
        var key = new OverviewInput(new OverviewTrigger.Key("Return"), new OverviewAction.Close());
        Assert.NotNull(OverviewDeclaration.Of(grid with { Inputs = [.. Enumerable.Repeat(key, 64)] }));
        Refused(grid with { Inputs = [.. Enumerable.Repeat(key, 65)] }, "65 inputs");
        var value = grid.ModeValues[0];
        Assert.NotNull(OverviewDeclaration.Of(grid with { ModeValues = [.. Enumerable.Repeat(value, 8)], ItemValues = [.. Enumerable.Repeat(value, 4)] }));
        Refused(grid with { ModeValues = [.. Enumerable.Repeat(value, 9)] }, "drives 9 values");
        Refused(grid with { ItemValues = [.. Enumerable.Repeat(value, 5)] }, "5 values of each item");
        Refused(grid with { ModeValues = [] }, "reads mode value 0");
        Refused(grid with { ItemValues = [] }, "reads item value 0");
        Refused(grid with { Inputs = [new(new OverviewTrigger.Click(1), new OverviewAction.Close())] }, "clicks node 1");
        Refused(grid with { Inputs = [new(new OverviewTrigger.Key("Up"), new OverviewAction.Step(0))] }, "moves the choice nowhere");
        Refused(grid with { Inputs = [new(new OverviewTrigger.Key("Up"), new OverviewAction.Number(0))] }, "moves the choice nowhere");
        Refused(grid with { Inputs = [new(new OverviewTrigger.Key(""), new OverviewAction.Close())] }, "is not 1 to 256 bytes");
        Refused(grid with { Inputs = [new(new OverviewTrigger.Key(new string('k', 257)), new OverviewAction.Close())] }, "is not 1 to 256 bytes");
        Assert.NotNull(OverviewDeclaration.Of(grid with { Entry = new OverviewEntry.Key(new string('k', 256)) }));
        Refused(grid with { Entry = new OverviewEntry.Pointer("Alt", 0x113) }, "is not BTN_LEFT");
        Assert.Throws<ArgumentException>(() => new OverviewEntry.Key("Super+E") { ConfigAction = new string('a', 257) });
        Refused(grid with { Nodes = [grid.Nodes[0] with { Transform = "Light" }] }, "no Homography");
        Refused(grid with { Nodes = [grid.Nodes[0] with { Tint = "Tile" }] }, "no OverviewTint");
        Refused(grid with { Nodes = [grid.Nodes[0] with { Depth = "Tile" }] }, "no double");
        var drag = modes[1].Drag!;
        Refused(modes[1] with { Drag = drag with { ScaleX = double.NaN } }, "the drag's scale is not finite");
        Refused(modes[1] with { Drag = drag with { MinY = 1, MaxY = 0.5 } }, "least value is over its most");
        Refused(modes[1] with { Drag = drag with { Snap = 1 } }, "not both");
        Refused(modes[1] with { Drag = drag with { Pages = new OverviewPaging(0) } }, "a finite number above 0");
        Refused(modes[1] with { Wheel = new OverviewWheel(1) { Min = 2, Max = 1 } }, "the wheel's least value");
        // 64 for_each templates of the cube's frame program: past the cost after the expansion.
        var row = modes[1];
        Refused(row with { Nodes = [.. Enumerable.Repeat(row.Nodes[0], 64)] }, "after its expansion");
    }

    /// <summary>CX12-2: a payload that names an output twice is refused (a node's field would read the first of them).</summary>
    [Fact]
    public void APayloadThatNamesAnOutputTwiceIsRefused()
    {
        static string Payload(params string[] outputs)
        {
            var bytes = new List<byte>("KOP1"u8.ToArray());
            bytes.AddRange(BitConverter.GetBytes((ushort)outputs.Length));
            foreach (var output in outputs)
            {
                var name = System.Text.Encoding.UTF8.GetBytes(output);
                bytes.Add((byte)name.Length);
                bytes.AddRange(name);
            }
            bytes.AddRange(BitConverter.GetBytes((ushort)0));
            bytes.Add(1);
            bytes.Add(5);
            bytes.AddRange("frame"u8.ToArray());
            bytes.AddRange(BitConverter.GetBytes(1u));
            bytes.AddRange(BitConverter.GetBytes(BitConverter.DoubleToInt64Bits(0.0)));
            // r0 = const f64 0; every output <- r0.
            var raw = new List<(byte Op, int A)> { (1, 0) };
            for (int i = 0; i < outputs.Length; i++) raw.Add((4, i));
            bytes.AddRange(BitConverter.GetBytes((uint)raw.Count));
            foreach (var (op, a) in raw)
            {
                bytes.Add(op);
                bytes.Add(0);
                bytes.AddRange(BitConverter.GetBytes(a));
                bytes.AddRange(BitConverter.GetBytes(0));
                bytes.AddRange(BitConverter.GetBytes(0));
            }
            return Convert.ToBase64String(bytes.ToArray());
        }
        Assert.Equal(["A", "B"], OverviewPrograms.Replay(Payload("A", "B")).Outputs);
        var refused = Assert.Throws<OverviewException>(() => OverviewPrograms.Replay(Payload("A", "A")));
        Assert.Contains("names the output A twice", refused.Message);
    }

    /// <summary>
    /// What kokeWM would refuse whole (a BadEnum drops the whole frame) or refuse as INVALID is
    /// refused by the SDK before sending: J-5392's causes and sources alone, the contract's enum
    /// values, and the drag's and the wheel's numbers as the wire's floats carry them.
    /// </summary>
    [Fact]
    public async Task WhatKokeWMWouldRefuseIsRefusedBeforeSending()
    {
        var modes = await OverviewSample.ModesAsync(shared);
        var grid = modes[0];
        Assert.NotNull(OverviewDeclaration.Of(grid with { GroupCause = GroupSwitchCause.Cube, WindowSource = ActivationSource.Switcher }));
        foreach (var cause in new[] { GroupSwitchCause.Unspecified, GroupSwitchCause.ExtWorkspace, GroupSwitchCause.Builtin })
            Refused(grid with { GroupCause = cause }, "Expo or Cube");
        foreach (var source in new[] { ActivationSource.Unspecified, ActivationSource.Client })
            Refused(grid with { WindowSource = source }, "Overview or Switcher");
        Refused(grid with { Source = (OverviewSource)0 }, "no source of the contract");
        Refused(grid with { Closing = (OverviewClosing)0 }, "no closing of the contract");
        Refused(grid with { Inputs = [new(new OverviewTrigger.Key("Up"), new OverviewAction.Direction(SnapEdge.Unspecified))] }, "no direction of the contract");
        Refused(grid with { ModeValues = [grid.ModeValues[0] with { Precision = (EffectPrecision)0 }] }, "no precision of the contract");
        var row = modes[1];
        var drag = row.Drag!;
        Refused(row with { Drag = drag with { ScaleX = 1e39 } }, "the drag's scale is not finite");
        Refused(row with { Drag = drag with { MaxY = 1e39 } }, "clamp is not finite");
        Refused(row with { Drag = drag with { Pages = null, Snap = 1e-50 } }, "a finite number above 0");
        Refused(row with { Wheel = new OverviewWheel(1e39) }, "the wheel is not finite");
        Refused(row with { Wheel = new OverviewWheel(1) { Max = 1e39 } }, "the wheel is not finite");
    }

    /// <summary>The revision tells apart modes that differ only in a curve's table (a Curve.Lut prints no values of its own).</summary>
    [Fact]
    public async Task ModesOfAnotherCurveTableHaveAnotherRevision()
    {
        var grid = (await OverviewSample.ModesAsync(shared))[0];
        OverviewMode With(params float[] table) =>
            grid with { OpenAnimation = new UiAnimation.Timed(TimeSpan.FromMilliseconds(300), new Curve.Lut([.. table])) };
        Assert.Equal(Wired(With(0, 0.5f, 1)).Revision, Wired(With(0, 0.5f, 1)).Revision);
        Assert.NotEqual(Wired(With(0, 0.5f, 1)).Revision, Wired(With(0, 0.25f, 1)).Revision);
        var drag = (await OverviewSample.ModesAsync(shared))[1];
        OverviewMode Snapping(params float[] table) =>
            drag with { Drag = drag.Drag! with { SnapAnimation = new UiAnimation.Timed(TimeSpan.FromMilliseconds(300), new Curve.Lut([.. table])) } };
        Assert.NotEqual(Wired(Snapping(0, 0.5f, 1)).Revision, Wired(Snapping(0, 0.25f, 1)).Revision);
    }

    /// <summary>A driven value's target reads every OverviewSymbol (the freeze table 1.4), the item's rectangle too.</summary>
    [Fact]
    public async Task ATargetReadsTheItemsRectangle()
    {
        var grid = (await OverviewSample.ModesAsync(shared))[0];
        var width = new OverviewValue(s => s.ItemRight - s.ItemLeft + (s.ItemBottom - s.ItemTop) * 1000, new UiAnimation.Spring(0.5f, 1));
        var decl = OverviewDeclaration.Of(grid with { ItemValues = [width] });
        var target = Assert.Single(decl.ItemValues).Target;
        var reads = WireMapping.ToWire(new Command.DeclareOverview(new OverviewModeId(1), decl)).DeclareOverview.Body.ItemValues[0].Target.Inputs.Select(i => i.Overview).ToList();
        Assert.Equal(
            [W.OverviewSymbol.ItemLeft, W.OverviewSymbol.ItemTop, W.OverviewSymbol.ItemRight, W.OverviewSymbol.ItemBottom],
            reads.Order());
        var rect = new Dictionary<W.OverviewSymbol, double>
        {
            [W.OverviewSymbol.ItemLeft] = 10, [W.OverviewSymbol.ItemTop] = 2, [W.OverviewSymbol.ItemRight] = 30, [W.OverviewSymbol.ItemBottom] = 7,
        };
        var slot = new double[1];
        Kir1State.Run(target.Code, slot, [.. reads.Select(r => rect[r])]);
        Assert.Equal(20 + 5000, slot[0]);
    }

    [Fact]
    public async Task TheModesGoToAConnectionOfStage4AfterTheOtherDeclarationsWithIdsInTheirOrder()
    {
        var modes = await OverviewSample.ModesAsync(shared);
        var opening = Opening(new PolicyBuilder(Context(4)).OverviewModes([.. modes]).Build());
        var declared = opening.OfType<Command.DeclareOverview>().ToList();
        Assert.Equal([1u, 2u, 3u, 4u], declared.Select(d => d.Id.Value));
        Assert.All(declared, d => Assert.NotNull(d.Mode));
        using var log = new StringWriter();
        var tier3 = Opening(new PolicyBuilder(Context(3, log)).OverviewModes([.. modes]).Build());
        Assert.DoesNotContain(tier3, c => c is Command.DeclareOverview);
        Assert.Contains("overview modes need stage 4", log.ToString());
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Context(4)).OverviewModes([.. Enumerable.Repeat(modes[0], 2)]));
    }

    [Fact]
    public void TheOverviewCommandsAreVersion4sAndAStage3SessionIsSentNoneWarnedOnceAKind()
    {
        W.Command declare = new() { DeclareOverview = new W.DeclareOverview { Id = new W.OverviewModeId { Value = 1 } } };
        W.Command answer = new() { Overview = new W.OverviewCommand { Mode = new W.OverviewModeId { Value = 1 }, Close = new W.Empty(), Instance = 3, Request = 4 } };
        Assert.Equal(4u, TierGate.VersionOf(declare));
        Assert.Equal(4u, TierGate.VersionOf(answer));
        using var log = new StringWriter();
        var gate = new TierGate(3, log, "test");
        Assert.Empty(gate.Commands([declare, answer, declare, answer]));
        var warned = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        Assert.Equal(2, warned.Length);
        Assert.Contains(warned, l => l.Contains("DeclareOverview"));
        Assert.Contains(warned, l => l.Contains("Overview;"));
        Assert.Equal([declare, answer], new TierGate(4, TextWriter.Null, "test").Commands([declare, answer]));
    }

    /// <summary>CX2-10, CX3-6: the event names the mode, the action and what was chosen, and its answer carries the instance and the request back unchanged.</summary>
    [Fact]
    public void ACustomActionIsAnsweredWithItsInstanceAndRequestUnchanged()
    {
        var wire = new W.Event
        {
            OverviewCustom = new W.OverviewCustom
            {
                Mode = new W.OverviewModeId { Value = 3 },
                Action = 7,
                Window = new W.PolicyWindowId { Index = 5, Generation = 2 },
                Output = new W.PolicyOutputId { Value = 1 },
                Revision = 0xdead_beef,
                Instance = 41,
                Request = 0xffff_fff0,
            },
        };
        var custom = Assert.IsType<Event.OverviewCustom>(WireMapping.ToSdk(wire));
        Assert.Equal((3u, 7u, new WindowId(5, 2), (GroupId?)null, new OutputId(1), 0xdead_beefu, 41u, 0xffff_fff0u),
            (custom.Mode.Value, custom.Action, custom.Window!.Value, custom.Group, custom.Output, custom.Revision, custom.Instance, custom.Request));
        var policy = new PolicyBuilder(Context(4)).OnOverviewCustom((changes, e) => changes.Answer(e, OverviewAnswer.Choose)).Build();
        var answers = policy.Notify(new World(), custom);
        var answered = WireMapping.ToWire(Assert.Single(answers)).Overview;
        Assert.Equal((3u, W.OverviewCommand.KindOneofCase.Choose, 41u, 0xffff_fff0u), (answered.Mode.Value, answered.KindCase, answered.Instance, answered.Request));
        Assert.Equal(W.OverviewCommand.KindOneofCase.Close, WireMapping.ToWire(custom.Close()).Overview.KindCase);
    }

    [Fact]
    public void ARequestFromADeclaredModeNamesIt()
    {
        var activate = WireMapping.ToSdk(new W.Request
        {
            Activate = new W.Activate { Id = new W.PolicyWindowId { Index = 1 }, Source = W.ActivationSource.Overview, Mode = new W.OverviewModeId { Value = 2 } },
        });
        Assert.Equal(new OverviewModeId(2), Assert.IsType<Request.Activate>(activate).Mode);
        var group = WireMapping.ToSdk(new W.Request
        {
            ActivateGroup = new W.ActivateGroupRequest { Output = new W.PolicyOutputId { Value = 1 }, Group = new W.GroupId { Value = 2 }, Cause = W.GroupSwitchCause.Cube },
        });
        Assert.Null(Assert.IsType<Request.ActivateGroup>(group).Mode);
    }
}

/// <summary>The translator on overview frame programs: what it refuses of them, and that its budget and bounds hold for them as for a simulation's entries.</summary>
public class OverviewTranslatorTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    static string Frame(string outputs, string body) => $$"""
        using Koke.Policy.Sdk.Overview;
        using Koke.Policy.Sdk.Simulations;

        public struct Out { {{outputs}} }

        public sealed class F : OverviewFrame<Out>
        {
            protected override void Frame(ref Out o, in OverviewFrameInput i)
            {
                {{body}}
            }
        }
        """;

    async Task<string> Diagnostics(string source) =>
        string.Join("\n", (await Translated.DiagnosticsAsync(shared, source)).Diagnostics);

    [Fact]
    public async Task AFrameProgramStoresEveryOutputFromZeroAndReadsItsInputsByKind()
    {
        var translated = await Translated.CompileAsync(shared, Frame("public Homography T; public double D;",
            "o.T.M11 = i.OutputWidth * i.ModeValue(1) + i.Config(\"effects.cube.zoom\"); o.D = i.ItemValue(0) - i.Open;"));
        var program = translated.Frame("F").Program;
        Assert.Equal(["T.M11", "T.M12", "T.M13", "T.M21", "T.M22", "T.M23", "T.M31", "T.M32", "T.M33", "D"], program.Outputs);
        Assert.Equal(
            ["Open", "OutputWidth", "ModeValue(1)", "Config(effects.cube.zoom)", "ItemValue(0)"],
            program.Inputs.Select(i => i switch
            {
                { Symbol: { } s } => s.ToString(),
                { Extra: OverviewExtra.ModeValue m } => $"ModeValue({m.Place})",
                { Extra: OverviewExtra.ItemValue v } => $"ItemValue({v.Place})",
                { Extra: OverviewExtra.Config c } => $"Config({c.Path})",
                _ => "?",
            }));
        var listing = Effects.Kir1Listing.Of(program.Code);
        Assert.DoesNotContain("load", listing);
        Assert.Equal(10, listing.Split('\n').Count(l => l.Contains("store")));
    }

    [Theory]
    [InlineData("public int N;", "o.N = 1;", "KOKE7013")]
    [InlineData("public double D;", "o.D = i.ModeValue((int)i.Open);", "KOKE7099")]
    [InlineData("public double D;", "o.D = i.ModeValue(8);", "KOKE7099")]
    [InlineData("public double D;", "string p = \"effects.cube.zoom\" + \"\"; o.D = i.Config(p);", "KOKE7008")]
    [InlineData("public double D;", "while (o.D < 1) o.D += 1;", "KOKE7002")]
    public async Task WhatAFrameProgramCannotBeIsRefusedAtItsLine(string outputs, string body, string code)
    {
        Assert.Contains($"error {code}: ", await Diagnostics(Frame(outputs, body)));
    }

    /// <summary>
    /// CX12-2: the payload keeps 255 bytes of an output's path, and the SDK finds a node's field by
    /// its path, so a path past 255 bytes is refused with a KOKE7014: a name that would share its
    /// first 255 bytes with another output's, a UTF-8 name of 86 three-byte characters, and a
    /// Homography whose lanes' paths pass it.
    /// </summary>
    [Theory]
    [InlineData("SharedPrefix")]
    [InlineData("Utf8")]
    [InlineData("HomographyLanes")]
    public async Task AnOutputPathPast255BytesIsRefused(string name)
    {
        string outputs = name switch
        {
            "SharedPrefix" => $"public double {new string('a', 256)}; public double {new string('a', 255)}; public Homography T;",
            "Utf8" => $"public double {new string('\u3042', 86)};",
            _ => $"public Homography {new string('h', 252)};",
        };
        var said = await Diagnostics(Frame(outputs, ""));
        Assert.Contains("error KOKE7014: ", said);
        Assert.Contains("more than the 255 bytes", said);
    }

    /// <summary>CX12-2: output paths of 255 bytes translate whole.</summary>
    [Fact]
    public async Task OutputPathsOf255BytesTranslateWhole()
    {
        var translated = await Translated.CompileAsync(shared, Frame($"public double {new string('a', 255)}; public Homography {new string('h', 251)};", ""));
        var outputs = translated.Frame("F").Program.Outputs;
        Assert.Equal(new string('a', 255), outputs[0]);
        Assert.Equal(new string('h', 251) + ".M33", outputs[^1]);
    }

    const long TwoGiB = 2L << 30;

    /// <summary>
    /// P0-1's hostile shapes as overview frames (three nested loops of 4,000, an inlining fan of
    /// depth 26, 64 × 1,024 iterations with a run-time if) are refused with a KOKE7014 before the
    /// compile's memory reaches 2 GiB, each in a child bounded to 2 GiB of heap and 60 s.
    /// </summary>
    [Theory]
    [InlineData("OverviewNestedLoops")]
    [InlineData("OverviewFanOut")]
    [InlineData("OverviewForkQuadratic")]
    public void AHostileFrameIsRefusedWellBelowTwoGiB(string name)
    {
        var file = Path.Combine(AppContext.BaseDirectory, "Samples", "Overview", "Hostile", name + ".cs");
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(60), "translate", file);
        Assert.True(run.Exit == 0, $"the bounded compile of {name} ended with {run.Exit} (-1: its 60 s ran out):\n{run.Output}");
        Assert.Contains("error KOKE7014: ", run.Output);
        long peak = long.Parse(run.Value("peak-kib"), CultureInfo.InvariantCulture) * 1024;
        Assert.True(peak < TwoGiB / 4, $"the compile of {name} peaked at {peak >> 20} MiB");
    }

    /// <summary>
    /// Deep nesting as a frame program's outputs (a struct nested 6,000 deep, the layouts'
    /// recursion) and as its statements (ifs nested 3,000 deep, in a frame and in a simulation's
    /// entry: Roslyn's operation tree overflowed the stack there before O1's guard, J-6624) is
    /// refused, by the translator's KOKE7014 or by Roslyn, in the bounded child, without
    /// overflowing its stack.
    /// </summary>
    [Theory]
    [InlineData("DeepOutputs")]
    [InlineData("DeepIfs")]
    [InlineData("DeepIfsSimulation")]
    public void ADeeplyNestedFrameIsRefusedWithoutOverflowingTheStack(string name)
    {
        var source = new System.Text.StringBuilder("using Koke.Policy.Sdk.Overview;\nusing Koke.Policy.Sdk.Simulations;\n");
        if (name == "DeepIfsSimulation")
        {
            // The same nesting in a simulation's entry: the guard is the translator's, not the frame's.
            source.Append("public struct St { public double D; }\n");
            source.Append("public sealed class G : WindowSimulation<St> { protected override void Step(ref St o, in SimulationInput i) {\n");
            for (int n = 0; n < 3000; n++) source.Append($"if (i.Dt > {n}) {{\n");
            source.Append("o.D = 1;\n").Append('}', 3000).Append("\n} }\n");
        }
        else if (name == "DeepOutputs")
        {
            for (int n = 0; n < 6000; n++) source.Append($"public struct S{n} {{ public S{n + 1} A; }}\n");
            source.Append("public struct S6000 { public double D; }\n");
            source.Append("public sealed class F : OverviewFrame<S0> { protected override void Frame(ref S0 o, in OverviewFrameInput i) { } }\n");
        }
        else
        {
            source.Append("public struct Out { public double D; }\n");
            source.Append("public sealed class F : OverviewFrame<Out> { protected override void Frame(ref Out o, in OverviewFrameInput i) {\n");
            for (int n = 0; n < 3000; n++) source.Append($"if (i.Open > {n}) {{\n");
            source.Append("o.D = 1;\n").Append('}', 3000).Append("\n} }\n");
        }
        using var dir = new TempDir();
        var file = dir.Sub(name + ".cs");
        File.WriteAllText(file, source.ToString());
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(60), "translate", file);
        Assert.True(run.Exit == 0, $"the bounded compile of {name} ended with {run.Exit} (-1: its 60 s ran out; 134: a stack overflow or an abort):\n{run.Output[..Math.Min(run.Output.Length, 4000)]}");
        Assert.Contains("compiled no", run.Output);
        Assert.Matches("error (KOKE7014|CS[0-9]+): ", run.Output);
    }

    /// <summary>
    /// Nesting just under the translator's syntax guard (J-6624: 1,000 levels) as ifs, as unary
    /// minuses in parentheses and as nested calls, in a frame: the bounded child compiles or
    /// refuses it, and its stack holds (no exit 134).
    /// </summary>
    [Theory]
    [InlineData("Ifs")]
    [InlineData("Negations")]
    [InlineData("Calls")]
    public void ANestingJustUnderTheGuardDoesNotOverflowTheStack(string name)
    {
        var body = new System.Text.StringBuilder();
        switch (name)
        {
            case "Ifs":
                for (int n = 0; n < 490; n++) body.Append($"if (i.Open > {n}) {{\n");
                body.Append("o.D = 1;\n").Append('}', 490);
                break;
            case "Negations":
                body.Append("o.D = ").Append(string.Concat(Enumerable.Repeat("-(", 490))).Append("i.Open").Append(')', 490).Append(';');
                break;
            default:
                body.Append("o.D = ").Append(string.Concat(Enumerable.Repeat("System.Math.Abs(", 325))).Append("i.Open").Append(')', 325).Append(';');
                break;
        }
        var source = "using Koke.Policy.Sdk.Overview;\npublic struct Out { public double D; }\n" +
            "public sealed class F : OverviewFrame<Out> { protected override void Frame(ref Out o, in OverviewFrameInput i) {\n" + body + "\n} }\n";
        using var dir = new TempDir();
        var file = dir.Sub(name + ".cs");
        File.WriteAllText(file, source);
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(60), "translate", file);
        Assert.True(run.Exit == 0, $"the bounded compile of {name} ended with {run.Exit} (-1: its 60 s ran out; 134: a stack overflow or an abort):\n{run.Output[..Math.Min(run.Output.Length, 4000)]}");
        Assert.Contains("compiled ", run.Output);
    }

    /// <summary>
    /// CX12-1: the host's compile deadline holds inside the translator for a frame program. A frame
    /// the structural budget lets through (4,096 iterations of 4,096 folded statements: a symbolic
    /// run of about 30 s on an idle machine, far past the deadline of 4 s) is stopped well before
    /// it would end and fails with the deadline's message; the next compile on the same compiler,
    /// under the same deadline, builds.
    /// </summary>
    [Fact]
    public void AFrameCompileStopsAtItsDeadlineAndTheNextBuilds()
    {
        var statements = string.Concat(Enumerable.Range(0, 4096).Select(k => $"x = x * 0.5 + {k}.0;\n"));
        var slowSource = "using Koke.Policy.Sdk.Overview;\npublic struct Out { public double D; }\n" +
            "public sealed class Slow : OverviewFrame<Out> { protected override void Frame(ref Out o, in OverviewFrameInput i) {\n" +
            "double x = 0;\nfor (int b = 0; b < 4096; b++) {\n" + statements + "}\no.D = x + i.Open;\n} }\n";
        var smallSource = "using Koke.Policy.Sdk.Overview;\npublic struct Out { public double D; }\n" +
            "public sealed class Small : OverviewFrame<Out> { protected override void Frame(ref Out o, in OverviewFrameInput i) { o.D = i.Open; } }\n";
        using var dir = new TempDir();
        var slow = dir.Sub("Slow.cs");
        var small = dir.Sub("Small.cs");
        File.WriteAllText(slow, slowSource);
        File.WriteAllText(small, smallSource);
        var run = Child.Run(TwoGiB, TimeSpan.FromSeconds(90), "deadline", "4000", slow, small);
        Assert.True(run.Exit == 0, $"the bounded compile ended with {run.Exit} (-1: its 90 s ran out):\n{run.Output}");
        Assert.Equal("yes", run.Value("deadline-stopped"));
        Assert.True(double.Parse(run.Value("stopped-after-ms"), CultureInfo.InvariantCulture) < 12_000, $"the deadline stopped the run late:\n{run.Output}");
        Assert.Equal("yes", run.Value("then-compiled"));
    }
}
