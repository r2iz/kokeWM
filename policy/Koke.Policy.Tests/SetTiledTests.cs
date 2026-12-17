// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

public class SetTiledTests
{
    static readonly TiledEdges LeftColumn = new(Top: true, Bottom: true, Left: true, Right: false);

    [Fact]
    public void ChangesSendsTheEdgesOfAWindowInTheWorldAlongItsPlace()
    {
        var world = SdkWorlds.DeskWith(1, 2);
        var rect = SdkWorlds.R(0, 30, 960, 1050);
        var changes = new Changes(world)
            .SetTiled(SdkWorlds.Id(1), LeftColumn)
            .Place(SdkWorlds.Id(1), rect)
            .SetTiled(SdkWorlds.Id(9), TiledEdges.All);
        Assert.Equal(
            [new Command.SetTiled(SdkWorlds.Id(1), LeftColumn), new Command.Place(SdkWorlds.Id(1), rect)],
            changes.Commands);
        var again = new Changes(world).SetTiled(SdkWorlds.Id(2), TiledEdges.None).SetTiled(SdkWorlds.Id(2), TiledEdges.None);
        Assert.Equal(2, again.Commands.Count);
    }

    [Fact]
    public void TheEdgesReachOnlyStageSixAndMatchTheSharedFrame()
    {
        var id = new WindowId(3, 1);
        var wire = new[]
        {
            WireMapping.ToWire(new Command.SetTiled(id, LeftColumn)),
            WireMapping.ToWire(new Command.SetTiled(id, TiledEdges.None)),
        };
        Assert.All(wire, c => Assert.Equal(6u, TierGate.VersionOf(c)));
        Assert.Null(wire[1].SetTiled.Edges);
        var reset = new W.Command { ResetDeclarations = new W.Empty() };
        for (uint v = 2; v < 6; v++)
            Assert.Equal(reset, Assert.Single(new TierGate(v, TextWriter.Null, "test").Commands([reset, .. wire])));
        var sent = new TierGate(6, TextWriter.Null, "test").Commands(wire);
        var message = new W.FromPolicy { Commands = new W.Commands { Commands_ = { sent } } };
        using var stream = new MemoryStream();
        message.WriteDelimitedTo(stream);
        Assert.Equal(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "tier6", "set-tiled.frames")), stream.ToArray());
    }

    [Fact]
    public void ANewWindowsEdgesGoOnlyToStageSix()
    {
        var reply = WireMapping.ToWire(
            new Reply.Manage(0, 30, new Size(960, 1050), WindowState.Normal, true, DecorationMode.Client) { Tiled = LeftColumn });
        Assert.Equal(new W.TiledEdges { Top = true, Bottom = true, Left = true }, reply.Manage.Tiled);
        Assert.Equal(reply, new TierGate(6, TextWriter.Null, "test").Reply(reply));
        var log = new StringWriter();
        for (uint v = 2; v < 6; v++)
        {
            var older = new TierGate(v, log, "test").Reply(reply);
            Assert.Null(older.Manage.Tiled);
            Assert.Equal(new W.ManageReply(reply.Manage) { Tiled = null }, older.Manage);
        }
        Assert.Contains("ManageReply.tiled", log.ToString());
        var untiled = WireMapping.ToWire(new Reply.Manage(0, 30, null, WindowState.Normal, true, DecorationMode.Client));
        Assert.Null(untiled.Manage.Tiled);
    }
}
