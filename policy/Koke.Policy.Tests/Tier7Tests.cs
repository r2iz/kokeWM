// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// Version 7 of the contract: what a client says of its toplevel (modal, its tag and its
/// description) and the bell, as the policy reads them. The frames are koke-policy's
/// (tests/tier7.rs writes and reads them): a new modal dialog, the same window in the world, a
/// bell of it and one of no window.
/// </summary>
public class Tier7Tests
{
    static readonly WindowId Dialog = new(4, 1), Editor = new(3, 1);

    static readonly ManageHints HintsBefore = new()
    {
        AppId = "org.example.Editor",
        Title = "Save changes?",
        Parent = Editor,
        Size = new Size(400, 200),
        Requested = WindowState.Normal,
    };

    static readonly WindowInfo WindowBefore = new()
    {
        Id = Dialog,
        AppId = "org.example.Editor",
        Title = "Save changes?",
        Rect = new Rect(100, 80, 400, 200),
        State = WindowState.Normal,
        Parent = Editor,
        Tag = "ws=0,1",
    };

    static byte[] Bytes() => File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "tier7", "toplevels-and-bell.frames"));

    static Task<List<W.ToPolicy>> Frames() => FrameBytes.ReadAll(Bytes(), W.ToPolicy.Parser);

    // The frames as a session of version 6 or lower has them, but for the bells, which it is not sent.
    static async Task<List<W.ToPolicy>> FramesBefore()
    {
        var frames = await Frames();
        var hints = frames[0].Request.Manage.Hints;
        (hints.Modal, hints.ToplevelTag, hints.ToplevelDescription) = (false, "", "");
        var window = Assert.Single(frames[1].WorldDelta.Windows);
        (window.Modal, window.ToplevelTag, window.ToplevelDescription) = (false, "", "");
        return frames;
    }

    // The world the frames' change is of.
    static W.World Before() => new()
    {
        Serial = 8,
        Windows = { new W.WindowInfo { Id = WireMapping.ToWire(Editor), Rect = new W.Rect { Width = 800, Height = 600 }, State = W.WindowState.Normal } },
        Stack = { WireMapping.ToWire(Editor) },
        WindowFocus = WireMapping.ToWire(Editor),
        KeyboardOwnerKind = W.OwnerKind.Window,
    };

    static ManageHints HintsOf(W.ToPolicy frame)
    {
        var manage = Assert.IsType<Request.Manage>(WireMapping.ToSdk(frame.Request));
        Assert.Equal(Dialog, manage.Id);
        return manage.Hints;
    }

    static WindowInfo WindowOf(W.ToPolicy frame)
    {
        var replica = new WorldReplica();
        replica.Full(Before());
        Assert.Equal((WorldFollow.Held, null), replica.Delta(frame.WorldDelta));
        var world = WireMapping.ToSdk(replica.World!);
        Assert.Equal(9UL, world.Serial);
        Assert.Equal([Editor, Dialog], world.Windows.Select(w => w.Id));
        return world.Windows[1];
    }

    [Fact]
    public async Task TheSharedFramesAreTheSdksTypes()
    {
        var frames = await Frames();
        Assert.Equal(4, frames.Count);
        Assert.Equal(Bytes(), FrameBytes.Of([.. frames]));
        Assert.Equal(HintsBefore with { Modal = true, ToplevelTag = "confirm-close", ToplevelDescription = "保存の確認" }, HintsOf(frames[0]));
        Assert.Equal(WindowBefore with { Modal = true, ToplevelTag = "confirm-close", ToplevelDescription = "保存の確認" }, WindowOf(frames[1]));
        Assert.Equal(new Event.Bell(Dialog), WireMapping.ToSdk(frames[2].Event));
        Assert.Equal(new Event.Bell(null), WireMapping.ToSdk(frames[3].Event));
    }

    /// <summary>What a kokeWM of version 6 sends says none of it: no modal, no tag, no description.</summary>
    [Fact]
    public async Task ALowerSessionsWindowsHaveTheDefaults()
    {
        var frames = await FramesBefore();
        Assert.Equal(HintsBefore, HintsOf(frames[0]));
        Assert.Equal(WindowBefore, WindowOf(frames[1]));
        Assert.Equal((false, "", ""), (HintsBefore.Modal, HintsBefore.ToplevelTag, HintsBefore.ToplevelDescription));
        Assert.Equal((false, "", ""), (WindowBefore.Modal, WindowBefore.ToplevelTag, WindowBefore.ToplevelDescription));
    }

    [Fact]
    public async Task ANewWindowSaysWhatItsHintsDo()
    {
        var window = new NewWindow(new World(), Dialog, HintsOf((await Frames())[0]));
        Assert.Equal((true, "confirm-close", "保存の確認"), (window.Modal, window.ToplevelTag, window.ToplevelDescription));
        var before = new NewWindow(new World(), Dialog, HintsBefore);
        Assert.Equal((false, "", ""), (before.Modal, before.ToplevelTag, before.ToplevelDescription));
    }

    /// <summary>A session below version 7, which kokeWM never sends a bell, reads none (warned of once).</summary>
    [Fact]
    public async Task OnlyASessionOfVersion7HearsABell()
    {
        var frames = await Frames();
        Assert.All(frames[2..], f => Assert.True(new TierGate(7, TextWriter.Null, "host").Hears(f.Event)));
        for (uint version = 2; version < 7; version++)
        {
            var log = new StringWriter();
            var gate = new TierGate(version, log, "host");
            Assert.All(frames[2..], f => Assert.False(gate.Hears(f.Event), $"version {version}"));
            Assert.Contains("Bell (from kokeWM)", Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries)));
        }
    }

    // A session of `version` that is sent `frames` after the world they change: whether each rule's
    // window took the focus, and the bells its policy heard, with the serial of their world.
    static async Task<(bool ByModal, bool ByTag, List<(ulong Serial, WindowId? Window)> Bells)> Session(uint version, List<W.ToPolicy> frames)
    {
        List<(ulong, WindowId?)> bells = [];
        async Task<bool> Focused(Func<NewWindow, bool> rule)
        {
            bells.Clear();
            var serving = new GenerationalPolicy(
                context => new PolicyBuilder(context).Rule(rule, r => r.NoFocus()).OnBell((c, window) => bells.Add((c.World.Serial, window))).Build(),
                new GenerationLoader(), null, TimeProvider.System, TextWriter.Null, "host", long.MaxValue);
            var output = new MemoryStream();
            W.ToPolicy[] input =
            [
                new() { Welcome = new W.Welcome { ProtocolVersion = version } },
                new() { FullState = Before() },
                .. frames,
            ];
            await new PolicySession(new TrickleStream(FrameBytes.Of(input)), output, serving, "host").RunAsync();
            var sent = await FrameBytes.ReadAll(output.ToArray(), W.FromPolicy.Parser);
            return Assert.Single(sent, m => m.Answer is not null).Answer.Reply.Manage.Focus;
        }
        return (await Focused(w => w.Modal), await Focused(w => w.ToplevelTag == "confirm-close"), bells);
    }

    [Fact]
    public async Task APolicyOfVersion7MatchesTheWindowAndHearsTheBells()
    {
        var (byModal, byTag, bells) = await Session(7, await Frames());
        Assert.False(byModal);
        Assert.False(byTag);
        Assert.Equal([(9UL, Dialog), (9UL, null)], bells);
    }

    [Theory]
    [InlineData(2u)]
    [InlineData(3u)]
    [InlineData(4u)]
    [InlineData(5u)]
    [InlineData(6u)]
    public async Task TheSamePolicyRunsInALowerSessionWithoutThem(uint version)
    {
        var (byModal, byTag, bells) = await Session(version, await FramesBefore());
        Assert.True(byModal);
        Assert.True(byTag);
        Assert.Empty(bells);
    }
}
