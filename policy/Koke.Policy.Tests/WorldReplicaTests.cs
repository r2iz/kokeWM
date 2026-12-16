// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>The world the host holds, kept by kokeWM's whole worlds and changes (ADR-022 decision 6).</summary>
public class WorldReplicaTests
{
    static PolicyWindowId Id(uint index) => new() { Index = index };

    static WindowInfo Window(uint index, string title = "") => new()
    {
        Id = Id(index),
        Title = title,
        Rect = new Rect { Width = 100, Height = 100 },
        State = WindowState.Normal,
    };

    static World WorldOf(ulong serial, params uint[] windows)
    {
        var world = new World { Serial = serial, KeyboardOwnerKind = OwnerKind.Window };
        foreach (var n in windows)
        {
            world.Windows.Add(Window(n));
            world.Stack.Add(Id(n));
        }
        if (windows.Length > 0) world.WindowFocus = Id(windows[0]);
        return world;
    }

    static WorldDelta Change(ulong serial, ulong @base) => new() { Serial = serial, Base = @base };

    [Fact]
    public void AChangeOfTheWorldHeldIsApplied()
    {
        var replica = new WorldReplica();
        Assert.Equal(WorldFollow.Held, replica.Full(WorldOf(1, 1, 5)));
        var delta = Change(2, 1);
        delta.Windows.Add(Window(7));
        delta.Windows.Add(Window(5, "changed"));
        delta.Windows.Add(Window(3));
        delta.Removed.Add(Id(1));
        delta.WindowFocus = new FocusUpdate();
        Assert.Equal((WorldFollow.Held, null), replica.Delta(delta));
        var world = replica.World!;
        Assert.Equal(2UL, world.Serial);
        Assert.Equal([3u, 5u, 7u], world.Windows.Select(w => w.Id.Index));
        Assert.Equal("changed", world.Windows[1].Title);
        Assert.Null(world.WindowFocus);
        Assert.Equal([Id(1), Id(5)], world.Stack);
    }

    /// <summary>An empty wrapper empties its part; a change without it leaves the part.</summary>
    [Fact]
    public void AnEmptyPartDiffersFromAnAbsentOne()
    {
        var replica = new WorldReplica();
        var full = WorldOf(1, 1, 2);
        full.Groups.Add(new GroupDecl { Id = new GroupId { Value = 7 } });
        replica.Full(full);
        var emptied = Change(2, 1);
        emptied.Stack = new StackUpdate();
        emptied.Groups = new GroupsUpdate();
        replica.Delta(emptied);
        Assert.Empty(replica.World!.Stack);
        Assert.Empty(replica.World!.Groups);
        Assert.Equal(Id(1), replica.World!.WindowFocus);
        replica.Delta(Change(3, 2));
        Assert.Equal(3UL, replica.World!.Serial);
        Assert.Empty(replica.World!.Stack);
    }

    [Fact]
    public void AChangeOfAShapeKokeWmNeverMakesIsRefused()
    {
        var both = Change(2, 1);
        both.Windows.Add(Window(3, "x"));
        both.Removed.Add(Id(3));
        var unknown = Change(2, 1);
        unknown.Removed.Add(Id(9));
        var twice = Change(2, 1);
        twice.Windows.Add(Window(4));
        twice.Windows.Add(Window(4));
        var badState = Change(2, 1);
        badState.Windows.Add(new WindowInfo(Window(1)) { State = (WindowState)9 });
        var badOwner = Change(2, 1);
        badOwner.KeyboardOwner = new KeyboardOwnerUpdate { Kind = (OwnerKind)0 };
        var cases = new (WorldDelta Delta, string Why)[]
        {
            (Change(2, 0), "Base"),
            (both, "RemovedAndChanged"),
            (unknown, "UnknownRemoved"),
            (twice, "Twice"),
            (badState, "BadEnum"),
            (badOwner, "BadEnum"),
        };
        foreach (var (delta, why) in cases)
        {
            var replica = new WorldReplica();
            replica.Full(WorldOf(1, 1, 3));
            Assert.Equal((WorldFollow.Resync, why), replica.Delta(delta));
            Assert.Equal(WorldOf(1, 1, 3), replica.World);
        }
    }

    /// <summary>One Resync, then the changes are dropped until the whole world comes.</summary>
    [Fact]
    public void TheHostAsksOnceAndWaitsForTheWholeWorld()
    {
        var replica = new WorldReplica();
        Assert.Equal((WorldFollow.Resync, null), replica.Delta(Change(2, 1)));
        replica.Full(WorldOf(4, 1));
        Assert.Equal((WorldFollow.Resync, "Base"), replica.Delta(Change(5, 3)));
        Assert.Equal((WorldFollow.Dropped, null), replica.Delta(Change(6, 5)));
        Assert.Equal(4UL, replica.World!.Serial);
        replica.Full(WorldOf(6, 1));
        Assert.Equal((WorldFollow.Held, null), replica.Delta(Change(7, 6)));
        Assert.Equal(WorldFollow.Forgot, replica.Welcome());
        Assert.Null(replica.World);
    }

    /// <summary>The world held is the host's own: changing the message it came in changes nothing.</summary>
    [Fact]
    public void TheWorldHeldIsACopy()
    {
        var replica = new WorldReplica();
        var full = WorldOf(1, 1);
        replica.Full(full);
        full.Windows[0].Title = "changed after";
        Assert.Equal("", replica.World!.Windows[0].Title);
    }
}
