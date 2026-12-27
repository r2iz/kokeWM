// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using static Koke.Policy.Tests.Decorated;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// Version 8 of the contract (ADR-047): the user's messages, and the overlays a policy shows for a
/// moment. The frames are koke-policy's (tests/tier8.rs writes and reads them).
/// </summary>
public class Tier8Tests
{
    static readonly World Empty = new() { Serial = 1 };

    static byte[] Bytes(string name) => File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "tier8", name));

    static PolicyContext Stage(uint version, TextWriter? log = null, UiSession? session = null) =>
        new() { ProtocolVersion = version, Log = log ?? TextWriter.Null, Ui = session ?? new UiSession() };

    static Box Sized(params Node[] children) => new() { Width = 120, Height = 40, Children = children };

    // A policy whose message "show" shows `overlay` and whose "hide" lets it go.
    static IPolicy Showing(PolicyContext context, Func<Overlay> overlay) => new PolicyBuilder(context)
        .Overlay(out var slot)
        .OnMessage("show", (c, _) => slot.Show(c, overlay()))
        .OnMessage("hide", (c, _) => slot.Hide(c))
        .Build();

    static IReadOnlyList<Command> Told(IPolicy policy, string name, string body = "") => policy.Notify(Empty, new Event.Message(name, body));

    static Event Refused(DeclarationRefusal reason, UiImageKey? image = null, uint id = 1) => new Event.DeclarationsRefused(
        [new RefusedDeclaration(DeclarationKind.Overlay, 0, "refused") { Reason = reason, Image = image, DeclaredId = id }]);

    [Fact]
    public async Task TheSharedMessagesAreTheSdksEvents()
    {
        var bytes = Bytes("messages-to-policy.frames");
        var frames = await FrameBytes.ReadAll(bytes, W.ToPolicy.Parser);
        Assert.Equal(bytes, FrameBytes.Of([.. frames]));
        Assert.Equal(
            [new Event.Message("volume", "42"), new Event.Message("mute", ""), new Event.Message("note", "音量\n42 %")],
            frames[..3].Select(f => WireMapping.ToSdk(f.Event)));
        var refused = Assert.IsType<Event.DeclarationsRefused>(WireMapping.ToSdk(frames[3].Event));
        Assert.Equal(
            [(DeclarationKind.Overlay, 1u, 7u, DeclarationRefusal.UnknownImage), (DeclarationKind.Overlay, 64u, 8u, DeclarationRefusal.Budget)],
            refused.Declarations.Select(r => (r.Kind, r.Index, r.DeclaredId!.Value, r.Reason!.Value)));
        Assert.NotNull(refused.Declarations[0].Image);
        Assert.Equal((null, ""), (refused.Declarations[1].Image, refused.Declarations[1].Detail));
    }

    /// <summary>What koke-policy reads is what the host writes: a tree with its place and its time, one with nothing but its size, one let go.</summary>
    [Fact]
    public void TheSharedOverlaysAreTheSdksCommands()
    {
        UiColor back = Colour.FromHex("#101014E6"), track = Colour.FromHex("#FFFFFF33"), bar = Colour.FromHex("#4ADE80FF");
        UiStyle Size(UiLength width, UiLength height) => new() { Width = width, Height = height };
        var filled = new UiNode
        {
            Id = new UiNodeId(3),
            Style = Size(new UiLength.Fraction(0.42f), new UiLength.Fraction(1)) with { Fill = new UiFill.Solid(bar) },
            Animation = Spring.With(0.25, 1),
        };
        var root = new UiNode
        {
            Id = new UiNodeId(1),
            Style = Size(new UiLength.Px(320), new UiLength.Px(56)) with
            {
                Direction = UiDirection.Row,
                AlignItems = UiAlign.Center,
                Gap = 12,
                CornerRadius = 16,
                Fill = new UiFill.Solid(back),
            },
            Children =
            [
                new UiNode
                {
                    Id = new UiNodeId(2),
                    Style = new UiStyle { Grow = 1, Height = new UiLength.Px(8), CornerRadius = 4, Fill = new UiFill.Solid(track) },
                    Children = [filled],
                },
                new UiNode { Id = new UiNodeId(4), Content = new UiContent.Text(new UiText.Literal("42")) },
            ],
        };
        var plain = new UiNode { Id = new UiNodeId(1), Style = Size(new UiLength.Px(1), new UiLength.Px(1)) };
        Command[] commands =
        [
            new Command.ShowOverlay(new OverlayId(7), new OverlayDecl(root, OverlayAnchor.Bottom)
            {
                Output = new OutputId(2),
                Margin = new Point(0, 96),
                Duration = TimeSpan.FromMilliseconds(1200),
            }),
            new Command.ShowOverlay(new OverlayId(8), new OverlayDecl(plain, OverlayAnchor.Center)),
            new Command.ShowOverlay(new OverlayId(7), null),
        ];
        var message = new W.FromPolicy { Commands = new W.Commands { Commands_ = { commands.Select(WireMapping.ToWire) } } };
        Assert.Equal(W.FromPolicy.Parser.ParseDelimitedFrom(new MemoryStream(Bytes("show-overlay.frames"))), message);
        Assert.Equal(Bytes("show-overlay.frames"), FrameBytes.Of(message));
    }

    [Fact]
    public async Task ALowerSessionHasNeither()
    {
        var command = WireMapping.ToWire(new Command.ShowOverlay(new OverlayId(1), null));
        var message = (await FrameBytes.ReadAll(Bytes("messages-to-policy.frames"), W.ToPolicy.Parser))[0].Event;
        Assert.Equal(8u, TierGate.VersionOf(command));
        Assert.Equal(command, Assert.Single(new TierGate(8, TextWriter.Null, "host").Commands([command])));
        Assert.True(new TierGate(8, TextWriter.Null, "host").Hears(message));
        for (uint version = 2; version < 8; version++)
        {
            var log = new StringWriter();
            var gate = new TierGate(version, log, "host");
            Assert.Empty(gate.Commands([command, command]));
            Assert.False(gate.Hears(message));
            Assert.Equal(2, log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries).Length);
        }
    }

    [Fact]
    public void AMessageRunsTheHandlersOfItsName()
    {
        List<string> heard = [];
        var policy = new PolicyBuilder(Stage(8))
            .OnMessage("volume", (_, body) => heard.Add($"volume {body}"))
            .OnMessage("volume", (_, body) => heard.Add($"again {body}"))
            .OnMessage("mute", (_, body) => heard.Add($"mute {body}"))
            .Build();
        Told(policy, "volume", "42");
        Told(policy, "Volume", "43");
        Told(policy, "mute");
        Assert.Equal(["volume 42", "again 42", "mute "], heard);
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(8)).OnMessage("", (_, _) => { }));
    }

    [Fact]
    public void ASlotShowsWhatItIsToldAndLetsItGo()
    {
        var log = new StringWriter();
        var policy = Showing(Stage(8, log), () => new Overlay(Sized()) { Anchor = OverlayAnchor.TopRight, Margin = new Point(8, 9), Output = new OutputId(3), Duration = TimeSpan.FromSeconds(2) });
        Assert.DoesNotContain(policy.Connected(Empty), c => c is Command.ShowOverlay);
        var shown = Assert.IsType<Command.ShowOverlay>(Assert.Single(Told(policy, "show")));
        Assert.Equal(new OverlayId(1), shown.Id);
        var overlay = shown.Overlay!;
        Assert.Equal(
            (OverlayAnchor.TopRight, new Point(8, 9), new OutputId(3), TimeSpan.FromSeconds(2)),
            (overlay.Anchor, overlay.Margin, overlay.Output!.Value, overlay.Duration));
        Assert.Equal(new UiLength.Px(120), overlay.Root.Style!.Width);
        // Shown again, whatever it showed: its time begins anew.
        Assert.Equal([shown], Told(policy, "show"));
        Assert.Equal([new Command.ShowOverlay(new OverlayId(1), null)], Told(policy, "hide"));
        Assert.Empty(log.ToString());
    }

    [Fact]
    public void ANodeKeepsItsIdFromOneShowingToTheNext()
    {
        static UiNode Bar(float part) => new Overlay(Sized(new Box { RelativeWidth = part }, new Text($"{part}"))).Root;
        Assert.Equal(Nodes(Bar(0.2f)).Select(n => n.Id), Nodes(Bar(0.8f)).Select(n => n.Id));
        Assert.Equal(3, Nodes(Bar(0.2f)).Select(n => n.Id).Distinct().Count());
    }

    [Fact]
    public void BeforeStage8NothingIsShownAndTheLogSaysSoOnce()
    {
        var log = new StringWriter();
        var policy = new PolicyBuilder(Stage(7, log))
            .Overlay(out var first)
            .Overlay(out var second)
            .OnBell((c, _) =>
            {
                first.Show(c, new Overlay(Sized(new Sprite(Image(1)))));
                second.Hide(c);
            })
            .Build();
        Assert.Empty(policy.Notify(Empty, new Event.Bell(null)));
        Assert.False(first.Supported);
        Assert.Contains("stage 8", Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries)));
    }

    [Fact]
    public void APolicyHasAtMostFourOverlays()
    {
        var builder = new PolicyBuilder(Stage(8)).Overlay(out _).Overlay(out _).Overlay(out _).Overlay(out var fourth);
        var changes = new Changes(Empty);
        fourth.Hide(changes);
        Assert.Equal(new Command.ShowOverlay(new OverlayId(4), null), Assert.Single(changes.Commands));
        Assert.Throws<InvalidOperationException>(() => builder.Overlay(out _));
    }

    /// <summary>An image goes before the first overlay that shows it, and again with one kokeWM refused for want of it: once a showing.</summary>
    [Fact]
    public void AnOverlaysImagesAreSentFirstAndAgainWhenKokeWmLacksOne()
    {
        var (one, other) = (Image(1), Image(2));
        var log = new StringWriter();
        var policy = Showing(Stage(8, log), () => new Overlay(Sized(new Sprite(one), new Sprite(other))));
        var first = Told(policy, "show");
        Assert.Equal([new Command.DeclareImage(one), new Command.DeclareImage(other)], first.Take(2));
        var shown = Assert.IsType<Command.ShowOverlay>(first[2]);
        Assert.Equal([shown], Told(policy, "show"));

        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, one.Key, id: 2)));
        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, Image(3).Key)));
        Assert.Equal(first, policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, one.Key)));
        Assert.Empty(log.ToString());
        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, one.Key)));
        Assert.Contains("overlay 1", log.ToString());

        Assert.Empty(policy.Notify(Empty, new Event.ImagesEvicted([other.Key])));
        Assert.Equal([new Command.DeclareImage(other), shown], Told(policy, "show"));
        Told(policy, "hide");
        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, one.Key)));
    }

    [Fact]
    public void ARefusalWithoutAnImageIsLogged()
    {
        var log = new StringWriter();
        var policy = Showing(Stage(8, log), () => new Overlay(Sized()));
        Told(policy, "show");
        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.Budget)));
        Assert.Contains("refused overlay 1 of the policy's (Budget): refused", log.ToString());
    }

    public static TheoryData<string, Node> NoOverlays() => new()
    {
        { "Width and a Height", new Box() },
        { "Width and a Height", new Box { Width = 641, Height = 40 } },
        { "Width and a Height", new Box { Width = 120, Height = 0.5f } },
        { "Width and a Height", new Box { Width = 120, RelativeHeight = 1 } },
        { "64 nodes", Sized([.. Enumerable.Range(0, 64).Select(_ => new Box())]) },
        { "role", Sized(new Box { Role = UiRole.Title }) },
        { "role", Sized(new Box { Clicked = (_, _) => { } }) },
        { "hover", Sized(new Box { Opacity = Prop.Look(n => n.Hovered ? 1f : 0.5f) }) },
        { "pressed", Sized(new Box { Opacity = Prop.Look(n => n.Pressed ? 1f : 0.5f) }) },
        { "interaction", Sized(new Box { OffsetX = Interaction.Pointer.X }) },
        { "OnAppear", Sized(new Box { OnPress = t => t.FadeTo(0.5, 100) }) },
        { "client area", Sized(new ClientArea()) },
        { "title", Sized(new WindowTitle()) },
        { "icon", Sized(new WindowIcon()) },
        { "backdrop", Sized(new Box { Backdrop = new UiBackdrop() }) },
        { "window's state", Sized(new Stateful()) },
    };

    sealed class Stateful : Component
    {
        protected override Node Build(DecorationState state) => new Box { Opacity = state.Focused ? 1 : 0.5f };
    }

    [Theory]
    [MemberData(nameof(NoOverlays))]
    public void ATreeKokeWmWouldRefuseIsRefusedAsItIsMade(string why, Node tree)
    {
        Assert.Contains(why, Assert.Throws<DecorationException>(() => new Overlay(tree)).Message);
    }

    [Fact]
    public void AnOverlayTakesItsAppearingAndItsNumbersWithinTheBounds()
    {
        var tree = Sized(new Box { OnAppear = t => t.FadeTo(0).Then().FadeTo(1, 200), Animation = Spring.Smooth });
        Assert.Single(new Overlay(tree).Root.Children);
        Assert.Equal(TimeSpan.Zero, new Overlay(tree).Declaration.Duration);
        Assert.Equal(TimeSpan.FromSeconds(10), new Overlay(tree) { Duration = Overlay.MaxDuration }.Declaration.Duration);
        foreach (var time in (TimeSpan[])[TimeSpan.Zero, TimeSpan.FromSeconds(-1), TimeSpan.FromSeconds(10.1)])
            Assert.Throws<ArgumentOutOfRangeException>(() => new Overlay(tree) { Duration = time });
        foreach (var margin in (Point[])[new(double.NaN, 0), new(0, double.PositiveInfinity), new(4097, 0)])
            Assert.Throws<ArgumentOutOfRangeException>(() => new Overlay(tree) { Margin = margin });
        Assert.Throws<ArgumentOutOfRangeException>(() => new Overlay(tree) { Anchor = 0 });
    }

    /// <summary>
    /// The host's warm-up shows an overlay with a text, colours and a motion: a policy's first, on
    /// code that never ran, takes longer than a call may (<see cref="Watchdog.Limit"/>), and its
    /// source would be put aside for it.
    /// </summary>
    [Fact]
    public async Task TheWarmUpShowsAnOverlay()
    {
        var sent = new MemoryStream();
        await Warmup.InMemoryAsync(sent);
        var frames = await FrameBytes.ReadAll(sent.ToArray(), W.FromPolicy.Parser);
        var shown = Assert.Single(frames.SelectMany(f => f.Commands?.Commands_ ?? []), c => c.ShowOverlay is not null);
        var parts = shown.ShowOverlay.Tree.Children;
        Assert.Contains(parts, part => part.Content?.Text?.Literal == "warm-up");
        Assert.Contains(parts, part => part.Animation is not null);
    }
}
