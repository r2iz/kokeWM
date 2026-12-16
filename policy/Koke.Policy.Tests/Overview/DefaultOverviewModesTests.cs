// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using Google.Protobuf;
using Koke.Policy.Defaults;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Sdk.Simulations;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Overview;

/// <summary>
/// The default package's four overview modes (O4, m7-plan 4.2 and 4.6): today's Rust expo, cube,
/// switcher and fast-switcher as declarations: their entries and the binding chain's names
/// (<c>KC/app/overview/open/chain.rs</c>, <c>config/bindings.rs</c>), the keys today's modes take
/// with the backward actions as the Shift keys, their sources, closings, holds, causes and
/// sources, backgrounds, motions, drags and wheels, every <c>[effects.cube]</c> value by its
/// config symbol, and the caps. Stage 1 of O4: the stage-4 default package does not declare them
/// yet (stage 3 turns it on); a package that gives them is declared after the policy's own modes,
/// and <see cref="PolicyBuilder.WithoutDefaultPackage"/> drops them.
/// </summary>
public class DefaultOverviewModesTests
{
    static readonly UiAnimation Circle300 = new UiAnimation.Timed(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle);
    static readonly UiAnimation Circle350 = new UiAnimation.Timed(TimeSpan.FromMilliseconds(350), Curve.WayfireCircle);
    static readonly UiAnimation Circle200 = new UiAnimation.Timed(TimeSpan.FromMilliseconds(200), Curve.WayfireCircle);
    static readonly UiAnimation Circle500 = new UiAnimation.Timed(TimeSpan.FromMilliseconds(500), Curve.WayfireCircle);

    static OverviewMode Named(string name) => name switch
    {
        "expo" => Expo.Mode(),
        "cube" => Cube.Mode(),
        "switcher" => Switcher.Mode(),
        "fast-switcher" => FastSwitcher.Mode(),
        _ => throw new ArgumentOutOfRangeException(nameof(name)),
    };

    static IEnumerable<(string Keys, OverviewAction Action)> Keys(OverviewMode mode) =>
        mode.Inputs.Where(i => i.On is OverviewTrigger.Key).Select(i => (((OverviewTrigger.Key)i.On).Keys, i.Action));

    [Fact]
    public void TheSetIsTheFourModesInTheOrderOfTodaysModes()
    {
        var all = DefaultOverviewModes.All();
        Assert.Equal(4, all.Length);
        Assert.Equal([typeof(ExpoFrame), typeof(CubeFrame), typeof(SwitcherFrame), typeof(FastSwitcherFrame)], all.Select(m => m.Frame.GetType()));
        Assert.All(all, m => Assert.True(m.DefaultPackage));
        Assert.NotSame(all[0], DefaultOverviewModes.All()[0]);
    }

    /// <summary>expo.rs: Mod+E (config.toml's "expo"), the grid of groups, the switch under it not sliding, a zoom of 300 ms circle, tiles at 0.7 but the one chosen (200 ms circle), #1A1A1AFF behind, hover chooses, a click shows the window under it or the tile's group (EXPO, OVERVIEW), the arrows, Return, KP_Enter, space and the numbers.</summary>
    [Fact]
    public void TheExpoIsTodaysExpo()
    {
        var expo = Expo.Mode();
        var entry = Assert.IsType<OverviewEntry.Key>(expo.Entry);
        Assert.Equal(("Mod+E", "expo"), (entry.Keys, entry.ConfigAction));
        Assert.Equal(OverviewSource.GroupGrid, expo.Source);
        Assert.Equal(OverviewClosing.AfterMotion, expo.Closing);
        // AU-1: today's expo matches its keys whatever the modifiers; the held Super of Mod+E is set aside.
        Assert.True(expo.HoldsModifiers);
        Assert.DoesNotContain(expo.Inputs, input => input.On is OverviewTrigger.Release);
        // overview.rs' overview_shows_group_switch: the expo's zoom shows the switch (Mode::Expo | Mode::Cube).
        Assert.True(expo.ShowsGroupSwitch);
        Assert.Equal((GroupSwitchCause.Expo, ActivationSource.Overview), (expo.GroupCause, expo.WindowSource));
        Assert.Equal(new UiColor(0x1a1a_1aff), expo.Background);
        Assert.Null(expo.BackgroundFromConfig);
        Assert.Equal(Circle300, expo.OpenAnimation);
        Assert.Null(expo.OpenAnimationFromConfig);
        Assert.True(expo.PointerChooses);
        var node = Assert.Single(expo.Nodes);
        Assert.Equal((OverviewView.Group, true, "Tile", "Light", (string?)null, false), (node.View, node.ForEach, node.Transform, node.Tint, node.Depth, node.Panels));
        Assert.Equal(2, expo.ModeValues.Count);
        Assert.All(expo.ModeValues, v => Assert.Equal((Circle300, EffectPrecision.Px), (v.Animation, v.Precision)));
        var light = Assert.Single(expo.ItemValues);
        Assert.Equal((Circle200, EffectPrecision.Fraction), (light.Animation, light.Precision));
        Assert.Null(expo.Drag);
        Assert.Null(expo.Wheel);
        List<(string, OverviewAction)> keys =
        [
            ("Return", new OverviewAction.ShowGroup()), ("KP_Enter", new OverviewAction.ShowGroup()), ("space", new OverviewAction.ShowGroup()),
            ("Left", new OverviewAction.Direction(SnapEdge.Left)), ("Right", new OverviewAction.Direction(SnapEdge.Right)),
            ("Up", new OverviewAction.Direction(SnapEdge.Top)), ("Down", new OverviewAction.Direction(SnapEdge.Bottom)),
            .. Enumerable.Range(1, 9).Select(n => ($"{n}", (OverviewAction)new OverviewAction.Number((uint)n))),
            .. Enumerable.Range(1, 9).Select(n => ($"KP_{n}", (OverviewAction)new OverviewAction.Number((uint)n))),
        ];
        Assert.Equal(keys, Keys(expo));
        var click = Assert.Single(expo.Inputs, i => i.On is OverviewTrigger.Click);
        Assert.Equal(new OverviewInput(new OverviewTrigger.Click(0), new OverviewAction.ShowUnderPointer()), click);
        Assert.DoesNotContain(expo.Inputs, i => i.On is OverviewTrigger.Release);
    }

    /// <summary>
    /// M8 (m8-plan 3.3, the user's Q7, recommendation (a); J-8675): after today's
    /// inputs, the expo's tile takes a drop whose action sends the lifted window into the
    /// workspace under the pointer, the expo staying open; the cube and the two switchers take
    /// no drop and send nothing (J-8416).
    /// </summary>
    [Fact]
    public void TheExpoSendsADroppedWindowAndTheOtherModesSendNothing()
    {
        var expo = Expo.Mode();
        Assert.Equal(new OverviewInput(new OverviewTrigger.Drop(0), OverviewAction.SendDragged()), expo.Inputs[^1]);
        Assert.Single(expo.Inputs, i => i.On is OverviewTrigger.Drop);
        var send = Assert.IsType<OverviewAction.SendWindow>(Assert.Single(expo.Inputs, i => i.Action is OverviewAction.SendWindow).Action);
        Assert.Equal((new SendWindow.Dragged(), new SendTarget.UnderPointer(), false), (send.Window, send.To, send.Follow));
        foreach (var mode in new[] { Cube.Mode(), Switcher.Mode(), FastSwitcher.Mode() })
        {
            Assert.DoesNotContain(mode.Inputs, i => i.On is OverviewTrigger.Drop || i.Action is OverviewAction.SendWindow);
            Assert.IsNotType<OverviewAction.SendWindow>(mode.Drag?.OnRelease);
        }
    }

    /// <summary>cube.rs: Alt+Ctrl and the left button, the output's row from the group shown, the switch under it not sliding, CUBE, a face per group with its panels, and every [effects.cube] value by its symbol.</summary>
    [Fact]
    public void TheCubeIsTodaysCube()
    {
        var cube = Cube.Mode();
        var entry = Assert.IsType<OverviewEntry.Pointer>(cube.Entry);
        Assert.Equal(("Alt+Ctrl", 0x110u, (string?)null), (entry.Modifiers, entry.Button, entry.ConfigAction));
        Assert.Equal(OverviewSource.GroupRow, cube.Source);
        Assert.Equal(OverviewClosing.AfterMotionAndAnswer, cube.Closing);
        Assert.False(cube.HoldsModifiers);
        Assert.True(cube.ShowsGroupSwitch);
        Assert.Equal(GroupSwitchCause.Cube, cube.GroupCause);
        Assert.Equal((new UiColor(0x1a1a_1aff), "effects.cube.background"), (cube.Background, cube.BackgroundFromConfig));
        Assert.Equal((Circle350, "effects.cube.opening"), (cube.OpenAnimation, cube.OpenAnimationFromConfig));
        Assert.False(cube.PointerChooses);
        var node = Assert.Single(cube.Nodes);
        Assert.Equal((OverviewView.Group, true, "Face", "Light", "Depth", true), (node.View, node.ForEach, node.Transform, node.Tint, node.Depth, node.Panels));
        Assert.Empty(cube.ModeValues);
        Assert.Empty(cube.ItemValues);
        Assert.Empty(cube.Inputs);
        var drag = Assert.IsType<OverviewDrag>(cube.Drag);
        Assert.Equal((0.02, 0.02, "effects.cube.speed_spin_horiz", "effects.cube.speed_spin_vert"), (drag.ScaleX, drag.ScaleY, drag.ScaleXFromConfig, drag.ScaleYFromConfig));
        Assert.Equal((-Math.PI / 4, Math.PI / 4), (drag.MinY, drag.MaxY));
        Assert.Null(drag.Snap);
        Assert.Equal(new OverviewPaging(2 * Math.PI) { Reversed = true }, drag.Pages);
        Assert.Equal((Circle350, "effects.cube.opening"), (drag.SnapAnimation, drag.SnapAnimationFromConfig));
        Assert.Equal(new OverviewAction.ShowGroup(), drag.OnRelease);
        var wheel = Assert.IsType<OverviewWheel>(cube.Wheel);
        Assert.Equal((0.07, "effects.cube.speed_zoom"), (wheel.Step, wheel.StepFromConfig));
        Assert.Equal((-1.5 - 0.1, 10 - 0.1), (wheel.Min, wheel.Max));
    }

    /// <summary>switcher.rs: Alt+Tab (config.toml's "switcher"; "switcher-backward" falls to it, its Alt+Shift+Tab the Shift+Tab key), every window of the output, held by the modifiers, at once, SWITCHER, a 500 ms circle fade.</summary>
    [Fact]
    public void TheSwitcherIsTodaysSwitcher()
    {
        var switcher = Switcher.Mode();
        var entry = Assert.IsType<OverviewEntry.Key>(switcher.Entry);
        Assert.Equal(("Alt+Tab", "switcher"), (entry.Keys, entry.ConfigAction));
        Assert.Equal(OverviewSource.OutputWindows, switcher.Source);
        Assert.Equal(OverviewClosing.AtOnce, switcher.Closing);
        Assert.True(switcher.HoldsModifiers);
        Assert.False(switcher.ShowsGroupSwitch);
        Assert.Equal(ActivationSource.Switcher, switcher.WindowSource);
        Assert.Equal(new UiColor(0x0000_0066), switcher.Background);
        Assert.Equal(Circle500, switcher.OpenAnimation);
        Assert.False(switcher.PointerChooses);
        var node = Assert.Single(switcher.Nodes);
        Assert.Equal((OverviewView.Window, true, "Card", "Light", "Depth", false), (node.View, node.ForEach, node.Transform, node.Tint, node.Depth, node.Panels));
        Assert.Equal(2, switcher.ModeValues.Count);
        Assert.All(switcher.ModeValues, v => Assert.Equal((new UiAnimation.None(), EffectPrecision.Px), (v.Animation, v.Precision)));
        Assert.Empty(switcher.ItemValues);
        Assert.Equal([("Tab", new OverviewAction.Step(1)), ("Shift+Tab", new OverviewAction.Step(-1))], Keys(switcher));
        Assert.Contains(new OverviewInput(new OverviewTrigger.Release(), new OverviewAction.ShowWindow()), switcher.Inputs);
        Assert.Equal(3, switcher.Inputs.Count);
        Assert.Null(switcher.Drag);
        Assert.Null(switcher.Wheel);
    }

    /// <summary>fast_switcher.rs: Alt+Escape (config.toml's "fast-switcher"; its backward one the Shift+Escape key), the shown windows in place, the others at 0.7, held, at once, SWITCHER; for_each and a transparent background (J-6835).</summary>
    [Fact]
    public void TheFastSwitcherIsTodaysFastSwitcher()
    {
        var fast = FastSwitcher.Mode();
        var entry = Assert.IsType<OverviewEntry.Key>(fast.Entry);
        Assert.Equal(("Alt+Escape", "fast-switcher"), (entry.Keys, entry.ConfigAction));
        Assert.Equal(OverviewSource.ShownOutputWindows, fast.Source);
        Assert.Equal(OverviewClosing.AtOnce, fast.Closing);
        Assert.True(fast.HoldsModifiers);
        Assert.Equal(ActivationSource.Switcher, fast.WindowSource);
        Assert.Equal(new UiColor(0), fast.Background);
        Assert.Equal(new UiAnimation.None(), fast.OpenAnimation);
        var node = Assert.Single(fast.Nodes);
        Assert.Equal((OverviewView.WindowsInPlace, true, "Window", "Light"), (node.View, node.ForEach, node.Transform, node.Tint));
        Assert.Equal([("Escape", new OverviewAction.Step(1)), ("Shift+Escape", new OverviewAction.Step(-1))], Keys(fast));
        Assert.Contains(new OverviewInput(new OverviewTrigger.Release(), new OverviewAction.ShowWindow()), fast.Inputs);
        Assert.Equal(3, fast.Inputs.Count);
        var scale = Assert.Single(fast.ModeValues);
        Assert.Equal(new UiAnimation.None(), scale.Animation);
    }

    /// <summary>
    /// J-6796: every key entry names config.toml's action, so that the chain opens it by the
    /// configured keys; the backward actions fall to the same mode (chain.rs' named), whose
    /// Shift key steps back as the backward key comes in once.
    /// </summary>
    [Fact]
    public void EveryKeyEntryNamesItsConfigActionAndTheBackwardActionsAreTheShiftKeys()
    {
        var all = DefaultOverviewModes.All();
        Assert.Equal(["expo", "switcher", "fast-switcher"], all.Select(m => m.Entry).OfType<OverviewEntry.Key>().Select(e => e.ConfigAction));
        Assert.Single(all, m => m.Entry is OverviewEntry.Pointer);
        Assert.DoesNotContain(all, m => m.Entry.ConfigAction is { } a && a.EndsWith("-backward", StringComparison.Ordinal));
        Assert.Contains(("Shift+Tab", (OverviewAction)new OverviewAction.Step(-1)), Keys(Switcher.Mode()));
        Assert.Contains(("Shift+Escape", (OverviewAction)new OverviewAction.Step(-1)), Keys(FastSwitcher.Mode()));
    }

    static IEnumerable<string> ConfigPaths(OverviewMode mode)
    {
        var decl = OverviewDeclaration.Of(mode);
        var programs = decl.ModeValues.Concat(decl.ItemValues).Select(v => v.Target).Append(decl.Frame);
        return programs.SelectMany(p => p.Inputs).OfType<IrInput.Config>().Select(c => c.Path)
            .Concat(new[] { mode.BackgroundFromConfig, mode.OpenAnimationFromConfig, mode.Drag?.ScaleXFromConfig, mode.Drag?.ScaleYFromConfig, mode.Drag?.SnapAnimationFromConfig, mode.Wheel?.StepFromConfig }.OfType<string>());
    }

    /// <summary>Every value today's modes read of config.toml ([effects.cube]: cube.rs, prism.rs) is named by its symbol; the other three read none.</summary>
    [Fact]
    public void EveryConfigValueTodaysModesReadIsNamedBySymbol()
    {
        Assert.Equal(
            ["effects.cube.background", "effects.cube.light", "effects.cube.opening", "effects.cube.speed_spin_horiz", "effects.cube.speed_spin_vert", "effects.cube.speed_zoom", "effects.cube.zoom"],
            ConfigPaths(Cube.Mode()).Distinct().Order(StringComparer.Ordinal));
        foreach (var name in new[] { "expo", "switcher", "fast-switcher" }) Assert.Empty(ConfigPaths(Named(name)));
    }

    /// <summary>Each mode is declared within the contract's caps (OverviewDeclaration.Of: costs, the expanded total of 65,536, limits) and is the default package's.</summary>
    [Theory]
    [InlineData("expo")]
    [InlineData("cube")]
    [InlineData("switcher")]
    [InlineData("fast-switcher")]
    public void EachModeIsDeclaredWithinTheCaps(string name)
    {
        var decl = OverviewDeclaration.Of(Named(name));
        Assert.InRange(decl.TotalCost, 1, OverviewDeclaration.MaxTotalCost);
        Assert.InRange(IrCost.Of(decl.Frame.Code).Units, 1, OverviewPrograms.MaxCost);
        Assert.True(decl.Mode.DefaultPackage);
    }

    // --- The default package's switch (stage 1: off) and the builder. ---

    static GenerationalPolicy Serving(Func<PolicyContext, IPolicy> create, IDefaultPackage package) =>
        new(create, new GenerationLoader(), null, new ManualClock(), TextWriter.Null, "host", defaultPackage: package);

    static List<W.Command> Opening(Func<PolicyContext, IPolicy> create, IDefaultPackage package, uint version = 4) =>
        Assert.Single(Serving(create, package).Start(version, null)).Commands.Commands_.ToList();

    static List<W.DeclareOverview> Overviews(List<W.Command> opening) =>
        [.. opening.Where(c => c.KindCase == W.Command.KindOneofCase.DeclareOverview).Select(c => c.DeclareOverview)];

    /// <summary>The shipped default package with its overview modes: what stage 3 (SWITCH) ships.</summary>
    sealed class WithModes : IDefaultPackage
    {
        public IReadOnlyList<WindowEffect> Effects() => DefaultEffects.Package.Effects();

        public IReadOnlyList<SimulationRule> SimulationRules() => DefaultEffects.Package.SimulationRules();

        public IReadOnlyList<OverviewMode> OverviewModes() => DefaultOverviewModes.All();
    }

    /// <summary>O4's stage 3: the default package kokeWM's hosts ship gives the four modes (today's Rust modes left the product path), and a stage-4 connection declares them as <see cref="WithModes"/> does.</summary>
    [Fact]
    public void TheShippedDefaultPackageDeclaresTheFourModes()
    {
        Assert.Equal(["Expo", "Cube", "Switcher", "FastSwitcher"], DefaultEffects.Package.OverviewModes().Select(m => m.Frame.GetType().Name.Replace("Frame", "")));
        var shipped = Overviews(Opening(c => new PolicyBuilder(c).Build(), DefaultEffects.Package));
        Assert.Equal(Overviews(Opening(c => new PolicyBuilder(c).Build(), new WithModes())), shipped);
        Assert.Equal(4, shipped.Count);
    }

    /// <summary>A package that gives the modes: a stage-4 connection declares them, the default package's, after the effects and the simulations.</summary>
    [Fact]
    public void APackageWithTheModesDeclaresThemOnStage4AfterTheSimulations()
    {
        var opening = Opening(c => new PolicyBuilder(c).Build(), new WithModes());
        var modes = Overviews(opening);
        Assert.Equal([1u, 2u, 3u, 4u], modes.Select(m => m.Id.Value));
        Assert.All(modes, m => Assert.True(m.DefaultPackage));
        int first = opening.FindIndex(c => c.KindCase == W.Command.KindOneofCase.DeclareOverview);
        Assert.True(first > opening.FindLastIndex(c => c.KindCase == W.Command.KindOneofCase.SetSimulationRules));
        Assert.Equal(["expo", "", "switcher", "fast-switcher"], modes.Select(m => m.Body.Entry.ConfigAction));
        foreach (uint version in new uint[] { 2, 3 })
            Assert.Empty(Overviews(Opening(c => new PolicyBuilder(c).Build(), new WithModes(), version)));
    }

    /// <summary>
    /// m8-stage5-freeze 2 (J-8419, J-8438, J-8676): a session of version 5 gets the
    /// expo with its drop (a command of version 5); one of version 4 gets the expo without it
    /// (the host's TierGate leaves the input out, warned once: the expo, its other inputs and its
    /// revision stay, never refused whole) and the other three modes as version 5 does.
    /// </summary>
    [Fact]
    public void TheExposDropGoesToAVersion5SessionAndTheExpoWithoutItToVersion4()
    {
        var five = Overviews(Opening(c => new PolicyBuilder(c).Build(), DefaultEffects.Package, 5));
        var four = Overviews(Opening(c => new PolicyBuilder(c).Build(), DefaultEffects.Package, 4));
        Assert.Equal(4, five.Count);
        Assert.Equal(W.OverviewInput.OnOneofCase.Drop, five[0].Body.Inputs[^1].OnCase);
        Assert.Equal(5u, TierGate.VersionOf(new W.Command { DeclareOverview = five[0] }));
        var stripped = five[0].Clone();
        stripped.Body.Inputs.RemoveAt(stripped.Body.Inputs.Count - 1);
        Assert.Equal(stripped, four[0]);
        Assert.Equal(Expo.Mode().Inputs.Count - 1, four[0].Body.Inputs.Count);
        Assert.Equal(4u, TierGate.VersionOf(new W.Command { DeclareOverview = four[0] }));
        Assert.Equal(five.Skip(1), four.Skip(1));
    }

    /// <summary>
    /// The expo of version 5 is the stage-4 fixture's (<c>overview-default</c>, which kokeWM's
    /// tests read) with its drop at the end, on its one tile node: what kokeWM's tests of the
    /// default expo's sends add to it (<c>declared_copy</c>'s <c>expo_that_sends</c>).
    /// </summary>
    [Fact]
    public void TheExpoOfVersion5IsTheFixturesWithItsDropAtTheEnd()
    {
        var fixture = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", "overview-default.json"))).RootElement;
        var commands = JsonParser.Default.Parse<W.FromPolicy>(fixture.GetProperty("frames")[0].GetRawText()).Commands.Commands_;
        var expo = Overviews(Opening(c => new PolicyBuilder(c).Build(), DefaultEffects.Package, 5))[0].Clone();
        var drop = expo.Body.Inputs[^1];
        Assert.Equal(new W.OverviewInput { Drop = 0, Action = new W.OverviewAction { SendWindow = new W.OverviewSend { Dragged = new W.Empty(), ToUnderPointer = new W.Empty() } } }, drop);
        expo.Body.Inputs.Remove(drop);
        Assert.Equal(commands[0].DeclareOverview, expo);
    }

    /// <summary>WithoutDefaultPackage drops them with the rest of the package.</summary>
    [Fact]
    public void APolicyThatOptsOutDeclaresNoDefaultMode()
    {
        Assert.Empty(Overviews(Opening(c => new PolicyBuilder(c).WithoutDefaultPackage().Build(), new WithModes())));
    }

    /// <summary>The policy's own modes come first (ids 1 on); the package's follow, but for those whose frame the policy declares itself (it gives them once).</summary>
    [Fact]
    public void ThePolicysModesComeFirstAndTheDefaultPackagesAfterThem()
    {
        var opening = Opening(c => new PolicyBuilder(c).OverviewModes(Switcher.Mode() with { Entry = new OverviewEntry.Key("Super+Tab") { ConfigAction = "switcher" } }).Build(), new WithModes());
        var modes = Overviews(opening);
        Assert.Equal(4, modes.Count);
        Assert.Equal(("Super+Tab", true), (modes[0].Body.Entry.Key, modes[0].DefaultPackage));
        Assert.Equal(["expo", "", "fast-switcher"], modes.Skip(1).Select(m => m.Body.Entry.ConfigAction));
        Assert.Equal([2u, 3u, 4u], modes.Skip(1).Select(m => m.Id.Value));
    }

    /// <summary>Past the contract's 16 modes together, the policy does not build: it says to declare fewer or opt out.</summary>
    [Fact]
    public void TheModesTogetherArePastTheCapWithThePackagesOnes()
    {
        var context = new PolicyContext { ProtocolVersion = 4, Log = TextWriter.Null, DefaultPackage = new WithModes() };
        // 14 of the policy's (expos of its own keys) and the package's cube, switcher and fast switcher.
        OverviewMode Mine(int n) => Expo.Mode() with { Entry = new OverviewEntry.Key($"Super+F{n}") };
        var builder = new PolicyBuilder(context).OverviewModes([.. Enumerable.Range(1, 14).Select(Mine)]);
        var refused = Assert.Throws<OverviewException>(() => builder.Build());
        Assert.Contains("WithoutDefaultPackage", refused.Message);
    }
}
