// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

public class WarpCursorTests
{
    [Fact]
    public void AGlobalPointReachesOnlyStageSixAndLeavesTheObservedPointerAlone()
    {
        var world = Tier2SdkTests.TwoOutputs();
        var at = new Point(-123.25, 45.5);
        var changes = new Changes(world).WarpCursor(at);
        Assert.Equal(world.Pointer, changes.World.Pointer);
        var warp = Assert.IsType<Command.WarpCursor>(Assert.Single(changes.Commands));
        Assert.Equal(at, warp.Position);
        var wire = WireMapping.ToWire(warp);
        Assert.Equal(6u, TierGate.VersionOf(wire));
        var reset = new W.Command { ResetDeclarations = new W.Empty() };
        for (uint v = 2; v < 6; v++)
            Assert.Equal(reset, Assert.Single(new TierGate(v, TextWriter.Null, "test").Commands([reset, wire])));
        var sent = new TierGate(6, TextWriter.Null, "test").Commands([wire]);
        var message = new W.FromPolicy { Commands = new W.Commands { Commands_ = { sent } } };
        using var stream = new MemoryStream();
        message.WriteDelimitedTo(stream);
        Assert.Equal(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "tier6", "warp-cursor.frames")), stream.ToArray());
    }

    [Fact]
    public void ChangesSkipsNonfinitePositions()
    {
        var changes = new Changes(Tier2SdkTests.TwoOutputs());
        changes.WarpCursor(new Point(double.NaN, 0)).WarpCursor(new Point(0, double.PositiveInfinity));
        Assert.Empty(changes.Commands);
    }
}
