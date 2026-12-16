// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Wire;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The caps of the UI kokeWM announces at the handshake (m6-stage3-freeze 1.1, K2's
/// <c>Welcome.ui_limits</c>): the host makes each connection's <see cref="UiSession"/> of the
/// nodes a slot takes that kokeWM's Welcome says, and the SDK's precompute and checks are sized
/// by it.
/// </summary>
public class UiLimitsTests
{
    const string Name = "koke-policy-test";

    static W.ToPolicy Welcome(uint version, uint? maxNodes) => new()
    {
        Welcome = maxNodes is { } nodes
            ? new W.Welcome { ProtocolVersion = version, UiLimits = new W.UiLimits { MaxNodes = nodes } }
            : new W.Welcome { ProtocolVersion = version },
    };

    static W.ToPolicy WorldAt(ulong serial) => new() { FullState = new W.World { Serial = serial } };

    static W.ToPolicy Ping(ulong nonce) => new() { Ping = new W.Ping { Nonce = nonce } };

    /// <summary>
    /// The nodes a slot takes are the ones Welcome announces; a Welcome that announces none (one
    /// of a version below 3, which has no UI) leaves the SDK's default, the floor of stage 3.
    /// </summary>
    [Theory]
    [InlineData(3u, 8192u, 8192u)]
    [InlineData(3u, 4096u, 4096u)]
    [InlineData(3u, null, 4096u)]
    [InlineData(2u, null, 4096u)]
    public async Task TheConnectionsSlotsTakeTheNodesWelcomeAnnounces(uint version, uint? announced, uint taken)
    {
        PolicyContext? started = null;
        var serving = new GenerationalPolicy(context =>
        {
            started = context;
            return new RecordingPolicy();
        }, new GenerationLoader(), null, TimeProvider.System, TextWriter.Null, Name, long.MaxValue);
        var output = new MemoryStream();
        await new PolicySession(new TrickleStream(FrameBytes.Of(Welcome(version, announced), WorldAt(1), Ping(4))), output, serving, Name).RunAsync();
        Assert.NotNull(started);
        Assert.Equal(version, started.ProtocolVersion);
        Assert.Equal(taken, started.Ui.NodeLimit);
    }

    [Theory]
    [InlineData(8192u, 8192u)]
    [InlineData(null, 4096u)]
    public void TheHostReadsTheNodesOfWelcome(uint? announced, uint taken)
    {
        Assert.Equal(taken, WireMapping.NodeLimitOf(Welcome(3, announced).Welcome));
    }

    // A decoration of `boxes` boxes over its client area: as many nodes and 2 more.
    static IPolicy Boxes(PolicyContext context, int boxes) => new PolicyBuilder(context)
        .Decorate(new Lambda(_ => new Column { Children = [.. Enumerable.Range(0, boxes).Select(_ => new Box()), new ClientArea { Grow = 1 }] }))
        .Build();

    static int Nodes(W.UiNode node) => 1 + node.Children.Sum(Nodes);

    /// <summary>
    /// A slot of more nodes than the stage's floor is declared when kokeWM announces that it
    /// takes them, and cannot be declared (the policy throws as it starts) when it announces the
    /// floor.
    /// </summary>
    [Fact]
    public void TheSdkSizesASlotByTheNodesKokeWmAnnounced()
    {
        var log = new StringWriter();
        var wide = new GenerationalPolicy(context => Boxes(context, 4500), new GenerationLoader(), null, TimeProvider.System, log, Name, long.MaxValue);
        var opening = wide.Start(3, null, nodeLimit: 8192);
        var declared = Assert.Single(opening.SelectMany(f => f.Commands?.Commands_ ?? []), c => c.KindCase == W.Command.KindOneofCase.UiDeclare);
        Assert.Equal(4502, Nodes(declared.UiDeclare.Decoration.Root));
        Assert.Contains($"{Name}: kokeWM takes 8192 nodes a slot", log.ToString());

        var narrow = new GenerationalPolicy(context => Boxes(context, 4500), new GenerationLoader(), null, TimeProvider.System, log, Name, long.MaxValue);
        var refused = narrow.Start(3, null, nodeLimit: UiSession.DefaultNodeLimit);
        Assert.DoesNotContain(refused.SelectMany(f => f.Commands?.Commands_ ?? []), c => c.KindCase == W.Command.KindOneofCase.UiDeclare);
        Assert.Contains("4096 nodes of a slot", log.ToString());
    }

    /// <summary>A session below stage 3 says nothing of the UI's caps.</summary>
    [Fact]
    public void ASessionBelowStage3SaysNoCaps()
    {
        var log = new StringWriter();
        var serving = new GenerationalPolicy(_ => new RecordingPolicy(), new GenerationLoader(), null, TimeProvider.System, log, Name, long.MaxValue);
        serving.Start(2, null);
        Assert.DoesNotContain("nodes a slot", log.ToString());
    }
}
