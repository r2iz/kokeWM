// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;

namespace Koke.Policy.Tests;

/// <summary>
/// m4-plan U1: <see cref="DirectionalFocus"/> picks the shown window next to the focused one in
/// a direction, by where the windows are in the world.
/// </summary>
public class DirectionalFocusTests
{
    /// <summary>
    /// The focused window 1 is in the middle (its middle at (1000, 500)); around it: 2 to the
    /// left level with it, 3 further left and higher (not across from it), 4 above, 5 below and
    /// to the right, 6 to the right and lower, overlapping 1's height only by a little, 7
    /// behind 6 at the same place.
    /// </summary>
    static World Around() => Desk() with
    {
        Windows =
        [
            Window(1, R(900, 400, 200, 200)),
            Window(2, R(500, 400, 200, 200)),
            Window(3, R(100, 0, 200, 200)),
            Window(4, R(950, 50, 200, 200)),
            Window(5, R(1300, 900, 200, 100)),
            Window(6, R(1400, 590, 200, 200)),
            Window(7, R(1400, 590, 200, 200)),
        ],
        Stack = [Id(1), Id(2), Id(3), Id(4), Id(5), Id(6), Id(7)],
        WindowFocus = Id(1),
    };

    public static TheoryData<Direction, uint?> Table => new()
    {
        // Across from it beats nearer but not across.
        { Direction.Left, 2 },
        { Direction.Up, 4 },
        // 6 overlaps 1's height (590 < 600): across, so before 5, which is nearer.
        { Direction.Right, 6 },
        // Below: 5 (middle (1400, 950)) and 6, 7 (middle (1500, 690)): none across 1's width
        // (900–1100); the nearest by along + 2 × across: 6 and 7 (190 + 1000) against 5 (450 +
        // 800); of 6 and 7 the frontmost, 6.
        { Direction.Down, 6 },
    };

    [Theory]
    [MemberData(nameof(Table))]
    public void TheNeighborIsAcrossFirstThenTheNearestThenTheFrontmost(Direction direction, uint? expected)
    {
        Assert.Equal(expected is { } n ? Id(n) : null, DirectionalFocus.Neighbor(Around(), direction));
    }

    [Fact]
    public void HiddenAndMinimizedWindowsAreNotNeighbors()
    {
        var world = Edited(Edited(Around(), 2, w => w with { Minimized = true }), 4, w => w with { HiddenByPolicy = true });
        Assert.Equal(Id(3), DirectionalFocus.Neighbor(world, Direction.Left));
        Assert.Equal(Id(3), DirectionalFocus.Neighbor(world, Direction.Up));
    }

    [Fact]
    public void WithoutAFocusedWindowThereIsNoNeighbor()
    {
        Assert.Null(DirectionalFocus.Neighbor(Around() with { WindowFocus = null }, Direction.Left));
        Assert.Null(DirectionalFocus.Neighbor(DeskWith(1), Direction.Left));
    }

    [Fact]
    public void TowardRaisesAndFocusesTheNeighbor()
    {
        var changes = new Changes(Around());
        DirectionalFocus.Toward(Direction.Left)(changes);
        Assert.Equal([Raise(2), Focus(2)], changes.Commands);

        var nothing = new Changes(Around() with { WindowFocus = Id(3) });
        DirectionalFocus.Toward(Direction.Left)(nothing);
        Assert.Empty(nothing.Commands);
    }
}
