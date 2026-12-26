// SPDX-License-Identifier: GPL-3.0-or-later
using System.Net.Sockets;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Wire;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

/// <summary>
/// Runs every kind of message through a session before Hello, in memory and then over a private
/// socket pair, so that kokeWM's first request is not JIT-cold (X2: the first request took
/// 5–12 ms without it, 0.1 ms with it). It uses a policy of its own, built with the SDK's parts
/// that a policy is made of (rules, placements, bindings, the window cycle, workspaces, event
/// handlers, an overlay), so that their code is warm too: the real policy sees only kokeWM. The
/// first overlay took 110–130 ms without it on a busy machine, past what a call may
/// (<see cref="Watchdog.Limit"/>).
/// </summary>
static class Warmup
{
    const string Name = "warm-up";
    const int SocketRounds = 8;

    public static async Task RunAsync()
    {
        await InMemoryAsync(Stream.Null);
        await OverSocketAsync();
    }

    static PolicySession Session(Stream input, Stream output) =>
        new(input, output, new GenerationalPolicy(Policy, new GenerationLoader(), null, TimeProvider.System, TextWriter.Null, Name), Name);

    // The parsers, the session, the mapping and the framing. What the session sends goes to `sent`.
    internal static async Task InMemoryAsync(Stream sent)
    {
        var input = new MemoryStream();
        var writer = new FrameWriter(input);
        await writer.WriteFrameAsync(Welcome());
        foreach (var message in Script()) await writer.WriteFrameAsync(message);
        input.Position = 0;
        await Session(input, sent).RunAsync();
    }

    // The asynchronous socket path: awaited round trips over a private socket pair, each message
    // followed by a ping whose pong comes after everything the session sends on it.
    static async Task OverSocketAsync()
    {
        var (ours, theirs) = Native.SocketPair();
        using var ourStream = new NetworkStream(ours, ownsSocket: true);
        using var theirStream = new NetworkStream(theirs, ownsSocket: true);
        var session = Session(theirStream, theirStream).RunAsync();
        var reader = new FrameReader(ourStream);
        var writer = new FrameWriter(ourStream);
        await reader.ReadFrameAsync();
        await writer.WriteFrameAsync(Welcome());
        ulong nonce = 0;
        for (int i = 0; i < SocketRounds; i++)
        {
            foreach (var message in Script())
            {
                await writer.WriteFrameAsync(message);
                await writer.WriteFrameAsync(new W.ToPolicy { Ping = new W.Ping { Nonce = ++nonce } });
                while (await reader.ReadFrameAsync() is { } body)
                {
                    var frame = W.FromPolicy.Parser.ParseFrom(body.Span);
                    if (frame.MsgCase == W.FromPolicy.MsgOneofCase.Pong && frame.Pong.Nonce == nonce) break;
                }
            }
        }
        ours.Shutdown(SocketShutdown.Send);
        await session;
    }

    static W.ToPolicy Welcome() => new() { Welcome = new W.Welcome { ProtocolVersion = PolicySession.ProtocolVersion } };

    // The warm-up's policy: a little of everything the SDK builds policies of.
    static IPolicy Policy(PolicyContext context) => new PolicyBuilder(context)
        .Place(Placement.OverParent().Or(Placement.Cascade()))
        .Rule(w => w.AppId == "warm-up-rule", r => r.Size(320, 200).Fullscreen().NoFocus())
        .CycleWindows("Alt+Tab", "Alt+Shift+Tab", includeHidden: false)
        .Bind("Mod+Q", FocusedWindow.Close())
        .Bind("Alt+Mod+F", c =>
        {
            if (c.World.Focused() is { } focused) c.ToggleState(focused.Id, WindowState.Fullscreen);
        })
        .ReturnWindowsHome()
        .Workspaces(columns: 2, rows: 2, switchWith: "Ctrl+Mod", takeWith: "Ctrl+Shift+Mod")
        .OnWindowMapped((c, w) => c.Raise(w.Id))
        .Overlay(out var overlay)
        .OnMessage(Name, (c, body) => overlay.Show(c, new Overlay(new Display(body)) { Margin = new Point(0, 1) }))
        .Build();

    // A name, a bar and a number, as an overlay has them.
    sealed class Display(string text) : Component
    {
        protected override Node Build(DecorationState state) => new Row
        {
            Width = 320,
            Height = 56,
            Padding = new UiEdges { Left = 20, Right = 20 },
            Gap = 14,
            AlignItems = UiAlign.Center,
            CornerRadius = 16,
            Background = Colour.FromHex("#101014E6"),
            BorderWidth = 1,
            BorderColour = Colour.White,
            Colour = Colour.White,
            FontSize = 14,
            Children =
            [
                new Text(text) { Width = 48, TextAlign = UiTextAlign.End },
                new Box { Key = text, RelativeWidth = 0.5f, RelativeHeight = 1, Grow = 1, Background = Colour.White, Animation = Spring.With(0.25, 1) },
            ],
        };
    }

    // The callbacks the warm-up's policy declares (two of the cycle, one, eight of the workspaces).
    const uint Callbacks = 11;

    // Every kind of message after Welcome but ping (the socket's round trips ping after each),
    // binding callbacks of each kind among them.
    static IEnumerable<W.ToPolicy> Script()
    {
        var id = new W.PolicyWindowId { Index = 1, Generation = 1 };
        var other = new W.PolicyWindowId { Index = 2, Generation = 1 };
        var rect = new W.Rect { X = 0, Y = 0, Width = 640, Height = 480 };
        var head = new W.HeadIdentity { Make = "warm-up", Model = "warm-up", Connector = "warm-up" };
        var window = new W.WindowInfo { Id = id, AppId = "warm-up", Title = "warm-up", Rect = rect, Output = new W.PolicyOutputId { Value = 1 }, State = W.WindowState.Normal };
        var second = new W.WindowInfo
        {
            Id = other,
            AppId = "warm-up",
            Title = "warm-up",
            Rect = new W.Rect { X = 32, Y = 32, Width = 640, Height = 480 },
            Output = new W.PolicyOutputId { Value = 1 },
            State = W.WindowState.Normal,
            Home = new W.Home { Head = head, Rect = rect },
        };
        var output = new W.OutputInfo { Id = new W.PolicyOutputId { Value = 1 }, Identity = head, Rect = rect, Usable = rect, Scale = 1, Powered = true };
        var world = new W.World
        {
            Serial = 1,
            Outputs = { output },
            Windows = { window, second },
            Stack = { id, other },
            WindowFocus = id,
#pragma warning disable CS0612 // version 1's world says where the pointer is
            Pointer = new W.Point { X = 1, Y = 1 },
#pragma warning restore CS0612
        };
        var hints = new W.ManageHints { AppId = "warm-up", Requested = W.WindowState.Normal, Parent = id };
        yield return new W.ToPolicy { FullState = world };
        yield return new W.ToPolicy { Request = new W.Request { Seq = 1, BudgetMs = 100, Manage = new W.Manage { Id = id, Hints = hints } } };
        yield return new W.ToPolicy { Request = new W.Request { Seq = 2, BudgetMs = 100, Manage = new W.Manage { Id = id, Hints = new W.ManageHints { AppId = "warm-up-rule" } } } };
        for (uint n = 1; n <= Callbacks; n++)
        {
            var callback = new W.CallbackId { Value = CallbackIds.Tag(0, n) };
            yield return new W.ToPolicy { Request = new W.Request { Seq = 2 + n, BudgetMs = 50, Binding = new W.Binding { Callback = callback } } };
        }
        yield return new W.ToPolicy { Request = new W.Request { Seq = 99, BudgetMs = 100, Activate = new W.Activate { Id = other, Token = new W.ActivationToken { FromFocused = true } } } };
        yield return new W.ToPolicy { Event = new W.Event { WindowMapped = window } };
        yield return new W.ToPolicy { Event = new W.Event { FocusChanged = new W.FocusChanged { Id = other } } };
        yield return new W.ToPolicy { Event = new W.Event { ModifiersReleased = new W.Empty() } };
        yield return new W.ToPolicy { Event = new W.Event { OutputsChanged = new W.OutputsChanged { Outputs = { output } } } };
        yield return new W.ToPolicy { Event = new W.Event { WindowUnmapped = other } };
        yield return new W.ToPolicy { Event = new W.Event { Message = new W.PolicyMessage { Name = Name, Body = Name } } };
    }
}
