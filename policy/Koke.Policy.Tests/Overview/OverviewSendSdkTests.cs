// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using Google.Protobuf;
using Koke.Policy.Defaults;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Overview;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Overview;

/// <summary>
/// The SDK's overview sends (stage 5; m8-plan 3.3, m8-stage5-freeze 1.1, 1.2, 1.5; W-O's O3): a
/// drop and the sends go on the wire as the mode says them; the SDK refuses, before sending,
/// each combination koke-policy refuses (<c>KP/overview.rs</c>' table), one rule at a time; the
/// shared sample <c>testdata/tier5/overview-send</c> is the SDK's declaration of overview-sample's
/// grid with its drop and key sends; a send's window change names its mode.
/// </summary>
public class OverviewSendSdkTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    static W.DeclareOverview Wired(OverviewMode mode, uint id = 1) =>
        WireMapping.ToWire(new Command.DeclareOverview(new OverviewModeId(id), OverviewDeclaration.Of(mode))).DeclareOverview;

    static OverviewInput Drop(int node = 0) => new(new OverviewTrigger.Drop(node), OverviewAction.SendDragged());

    static OverviewInput Key(string keys, OverviewAction action) => new(new OverviewTrigger.Key(keys), action);

    static OverviewAction.SendWindow Send(SendWindow window, SendTarget to) => new(window, to);

    /// <summary>The default expo (a grid of groups, its one node a ForEach Group view) with <paramref name="inputs"/> alone.</summary>
    static OverviewMode Grid(params OverviewInput[] inputs) => Expo.Mode() with { Inputs = inputs };

    /// <summary>The default switcher (the output's windows) with <paramref name="inputs"/> alone.</summary>
    static OverviewMode Windows(params OverviewInput[] inputs) => Switcher.Mode() with { Inputs = inputs };

    /// <summary>The default cube (the output's row of groups) without its drag, with <paramref name="inputs"/> alone.</summary>
    static OverviewMode Row(params OverviewInput[] inputs) => Cube.Mode() with { Drag = null, Inputs = inputs };

    static void Refused(OverviewMode mode, string says)
    {
        var e = Assert.Throws<OverviewException>(() => OverviewDeclaration.Of(mode));
        Assert.Contains(says, e.Message);
    }

    /// <summary>m8-stage5-freeze 1.1, 1.2: the drop's place and action, and each window and group a send can name, on the wire.</summary>
    [Fact]
    public void ADropAndTheSendsGoOnTheWireAsTheModeSaysThem()
    {
        var grid = Wired(Grid(
            Drop(),
            Key("Shift+1", Send(new SendWindow.UnderPointer(), new SendTarget.Number(1))),
            Key("Shift+Left", Send(new SendWindow.UnderPointer(), new SendTarget.Direction(SnapEdge.Left)) with { Follow = true }),
            Key("Shift+Return", Send(new SendWindow.UnderPointer(), new SendTarget.Chosen())))).Body.Inputs;
        Assert.Equal(W.OverviewInput.OnOneofCase.Drop, grid[0].OnCase);
        Assert.Equal(0u, grid[0].Drop);
        Assert.Equal(new W.OverviewSend { Dragged = new W.Empty(), ToUnderPointer = new W.Empty() }, grid[0].Action.SendWindow);
        Assert.Equal(new W.OverviewSend { UnderPointer = new W.Empty(), ToNumber = 1 }, grid[1].Action.SendWindow);
        Assert.Equal(new W.OverviewSend { UnderPointer = new W.Empty(), ToDirection = W.SnapEdge.Left, Follow = true }, grid[2].Action.SendWindow);
        Assert.Equal(new W.OverviewSend { UnderPointer = new W.Empty(), ToChosen = new W.Empty() }, grid[3].Action.SendWindow);
        var following = Wired(Grid(new OverviewInput(new OverviewTrigger.Drop(0), OverviewAction.SendDragged() with { Follow = true }))).Body.Inputs;
        Assert.Equal(new W.OverviewSend { Dragged = new W.Empty(), ToUnderPointer = new W.Empty(), Follow = true }, Assert.Single(following).Action.SendWindow);
        var cards = Wired(Windows(Key("Shift+2", Send(new SendWindow.Chosen(), new SendTarget.Number(2))),
            Key("Shift+Up", Send(new SendWindow.Chosen(), new SendTarget.Direction(SnapEdge.TopRight))))).Body.Inputs;
        Assert.Equal(new W.OverviewSend { Chosen = new W.Empty(), ToNumber = 2 }, cards[0].Action.SendWindow);
        Assert.Equal(new W.OverviewSend { Chosen = new W.Empty(), ToDirection = W.SnapEdge.TopRight }, cards[1].Action.SendWindow);
    }

    /// <summary>A drop or a send is part of what the revision says: a mode with one has another revision than without.</summary>
    [Fact]
    public void ADropChangesTheRevision()
    {
        Assert.NotEqual(Wired(Grid()).Revision, Wired(Grid(Drop())).Revision);
        Assert.NotEqual(Wired(Grid(Drop())).Revision, Wired(Grid(new OverviewInput(new OverviewTrigger.Drop(0), OverviewAction.SendDragged() with { Follow = true }))).Revision);
        Assert.Equal(Wired(Grid(Drop())).Revision, Wired(Grid(Drop())).Revision);
    }

    /// <summary>KP/overview.rs' drop rules, one at a time: its place, its source, a second one, a drag, its action (Follow either way).</summary>
    [Fact]
    public void TheSdkRefusesADropKokeWmRefuses()
    {
        Assert.NotNull(OverviewDeclaration.Of(Grid(Drop())));
        Assert.NotNull(OverviewDeclaration.Of(Grid(new OverviewInput(new OverviewTrigger.Drop(0), OverviewAction.SendDragged() with { Follow = true }))));
        Refused(Grid(Drop(1)), "drops on node 1");
        Refused(Grid(Drop(-1)), "drops on node -1");
        var tile = Expo.Mode().Nodes[0];
        Refused(Grid(Drop()) with { Nodes = [tile with { ForEach = false }] }, "not a ForEach node of a Group view");
        Refused(Windows(Drop()), "not a ForEach node of a Group view");
        Refused(Row(Drop()), "in a mode of another source than GroupGrid");
        Refused(Grid(Drop(), Drop()), "a second drop");
        Refused(Grid(Drop()) with { Drag = new OverviewDrag(1) }, "in a mode with a drag");
        Refused(Grid(new OverviewInput(new OverviewTrigger.Drop(0), new OverviewAction.Close())), "a drop's action is not SendDragged");
        Refused(Grid(new OverviewInput(new OverviewTrigger.Drop(0), Send(new SendWindow.Dragged(), new SendTarget.Number(1)))), "a drop's action is not SendDragged");
        Refused(Grid(new OverviewInput(new OverviewTrigger.Drop(0), Send(new SendWindow.UnderPointer(), new SendTarget.UnderPointer()))), "a drop's action is not SendDragged");
    }

    /// <summary>KP/overview.rs' send rules, one at a time: its window and group there, the dragged window outside a drop, the sources' windows and groups, the number's range, a direction, a drag's release.</summary>
    [Fact]
    public void TheSdkRefusesASendKokeWmRefuses()
    {
        Assert.NotNull(OverviewDeclaration.Of(Grid(Key("F1", Send(new SendWindow.UnderPointer(), new SendTarget.Number(64))))));
        Assert.NotNull(OverviewDeclaration.Of(Row(Key("F1", Send(new SendWindow.UnderPointer(), new SendTarget.Chosen())))));
        Assert.NotNull(OverviewDeclaration.Of(Windows(Key("F1", Send(new SendWindow.Chosen(), new SendTarget.Direction(SnapEdge.Right))))));
        Refused(Grid(Key("F1", Send(null!, new SendTarget.Number(1)))), "without its window");
        Refused(Grid(Key("F1", Send(new SendWindow.UnderPointer(), null!))), "without its group");
        Refused(Grid(Key("F1", OverviewAction.SendDragged())), "the dragged window outside a drop");
        Refused(Grid(new OverviewInput(new OverviewTrigger.Click(0), OverviewAction.SendDragged())), "the dragged window outside a drop");
        Refused(Windows(Key("F1", Send(new SendWindow.UnderPointer(), new SendTarget.Number(1)))), "the window under the pointer in a mode of no group source");
        Refused(Grid(Key("F1", Send(new SendWindow.Chosen(), new SendTarget.Number(1)))), "the chosen window in a mode of no window source");
        Refused(Windows(Key("F1", Send(new SendWindow.Chosen(), new SendTarget.UnderPointer()))), "to the group under the pointer in a mode of no group source");
        Refused(Windows(Key("F1", Send(new SendWindow.Chosen(), new SendTarget.Chosen()))), "to the chosen group in a mode of no group source");
        Refused(Grid(Key("F1", Send(new SendWindow.UnderPointer(), new SendTarget.Number(0)))), "to a number outside 1..=64");
        Refused(Grid(Key("F1", Send(new SendWindow.UnderPointer(), new SendTarget.Number(65)))), "to a number outside 1..=64");
        Refused(Grid(Key("F1", Send(new SendWindow.UnderPointer(), new SendTarget.Direction(SnapEdge.Unspecified)))), "in no direction of the contract");
        Refused(Grid(Key("F1", Send(new SendWindow.UnderPointer(), new SendTarget.Direction((SnapEdge)99)))), "in no direction of the contract");
        var cube = Cube.Mode();
        Refused(cube with { Drag = cube.Drag! with { OnRelease = Send(new SendWindow.UnderPointer(), new SendTarget.Chosen()) } }, "a drag's release does not send");
    }

    /// <summary>
    /// m8-stage5-freeze 4: the shared sample overview-send (K1's draft, which koke-policy reads)
    /// is overview-sample's grid with a drop on its tile and the two key sends as the SDK declares
    /// them: its mode's body is the SDK's, byte for byte.
    /// </summary>
    [Fact]
    public async Task TheSharedSampleIsTheSdksDeclarationOfTheGridWithItsSends()
    {
        var grid = (await OverviewSample.ModesAsync(shared))[0];
        var mode = grid with
        {
            Inputs =
            [
                .. grid.Inputs,
                Drop(),
                Key("Shift+1", Send(new SendWindow.UnderPointer(), new SendTarget.Number(1))),
                Key("Shift+Left", Send(new SendWindow.UnderPointer(), new SendTarget.Direction(SnapEdge.Left)) with { Follow = true }),
            ],
        };
        var sample = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier5", "overview-send.json"))).RootElement;
        var declared = sample.GetProperty("frames").EnumerateArray()
            .Where(f => f.TryGetProperty("from_policy", out _))
            .Select(f => JsonParser.Default.Parse<W.FromPolicy>(f.GetProperty("from_policy").GetRawText()))
            .SelectMany(f => f.Commands.Commands_)
            .Single(c => c.KindCase == W.Command.KindOneofCase.DeclareOverview)
            .DeclareOverview;
        var wired = Wired(mode);
        Assert.Equal(declared.Id, wired.Id);
        Assert.Equal(declared.Body, wired.Body);
        Assert.Equal(5u, TierGate.VersionOf(new W.Command { DeclareOverview = wired }));
    }

    /// <summary>A send's window change names its mode (m8-stage5-freeze 1.1's WindowChanged.overview); another change names none.</summary>
    [Fact]
    public void ASendsWindowChangeNamesItsMode()
    {
        var sent = new W.Event
        {
            WindowChanged = new W.WindowChanged
            {
                Info = new W.WindowInfo { Id = new W.PolicyWindowId { Index = 3, Generation = 1 } },
                Reason = W.ChangeReason.Interactive,
                Overview = new W.OverviewModeId { Value = 2 },
            },
        };
        var changed = Assert.IsType<Event.WindowChanged>(WireMapping.ToSdk(sent));
        Assert.Equal((ChangeReason.Interactive, new OverviewModeId(2)), (changed.Reason, changed.Overview));
        sent.WindowChanged.Overview = null;
        Assert.Null(Assert.IsType<Event.WindowChanged>(WireMapping.ToSdk(sent)).Overview);
    }
}
