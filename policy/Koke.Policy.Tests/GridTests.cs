// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Default;
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;

namespace Koke.Policy.Tests;

/// <summary>
/// Wayfire's grid (m4-plan E11): the focused window goes into a slot of its output's usable
/// area as the keypad lays them out, with a transition (Wayfire's crossfade 300 ms circle in the
/// default policy), and back to where it was.
/// </summary>
public class GridTests
{
    static readonly PolicyContext Stage2 = new() { ProtocolVersion = 2, Log = TextWriter.Null };

    static readonly Transition Crossfade = Transition.Crossfade(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle);

    /// <summary>The usable part of output 0 of <see cref="Desk"/>: 1920 × 1050 under a 30 px panel.</summary>
    static readonly Rect Usable = R(0, 30, 1920, 1050);

    [Fact]
    public void TheSlotsAreTheKeypadsLayoutOfTheUsableArea()
    {
        Assert.Equal(R(0, 555, 960, 525), Grid.SlotOf(Usable, GridSlot.BottomLeft));
        Assert.Equal(R(0, 555, 1920, 525), Grid.SlotOf(Usable, GridSlot.Bottom));
        Assert.Equal(R(960, 555, 960, 525), Grid.SlotOf(Usable, GridSlot.BottomRight));
        Assert.Equal(R(0, 30, 960, 1050), Grid.SlotOf(Usable, GridSlot.Left));
        Assert.Equal(Usable, Grid.SlotOf(Usable, GridSlot.Center));
        Assert.Equal(R(960, 30, 960, 1050), Grid.SlotOf(Usable, GridSlot.Right));
        Assert.Equal(R(0, 30, 960, 525), Grid.SlotOf(Usable, GridSlot.TopLeft));
        Assert.Equal(R(0, 30, 1920, 525), Grid.SlotOf(Usable, GridSlot.Top));
        Assert.Equal(R(960, 30, 960, 525), Grid.SlotOf(Usable, GridSlot.TopRight));
    }

    /// <summary>
    /// A slot places the focused window there with the transition (on the output it is on); the
    /// middle one maximizes it; the restore puts it back where it was before its first slot, or
    /// takes it out of its maximize.
    /// </summary>
    [Fact]
    public void TheFocusedWindowGoesIntoASlotAndBack()
    {
        var grid = new Grid(Crossfade);
        var world = DeskWith(1, 2);
        var before = In(world, 1).Rect;

        var left = new Changes(world);
        grid.Put(left, GridSlot.Left);
        Assert.Equal([new Command.Place(Id(1), R(0, 30, 960, 1050)) { Transition = Crossfade }], left.Commands);

        var top = new Changes(left.World);
        grid.Put(top, GridSlot.TopRight);
        Assert.Equal([new Command.Place(Id(1), R(960, 30, 960, 525)) { Transition = Crossfade }], top.Commands);

        var back = new Changes(top.World);
        grid.Restore(back);
        Assert.Equal([new Command.Place(Id(1), before) { Transition = Crossfade }], back.Commands);
        var again = new Changes(back.World);
        grid.Restore(again);
        Assert.Empty(again.Commands);

        var center = new Changes(world);
        grid.Put(center, GridSlot.Center);
        Assert.Equal([new Command.SetState(Id(1), WindowState.Maximized) { Transition = Crossfade }], center.Commands);
        var unmaximized = new Changes(center.World);
        grid.Restore(unmaximized);
        Assert.Equal([new Command.SetState(Id(1), WindowState.Normal) { Transition = Crossfade }], unmaximized.Commands);
    }

    /// <summary>A maximized window leaves its maximize for a slot; without a focused window nothing is sent.</summary>
    [Fact]
    public void AMaximizedWindowLeavesItsMaximizeForASlot()
    {
        var grid = new Grid(Crossfade);
        var world = Edited(DeskWith(1), 1, w => w with { State = WindowState.Maximized, Rect = Usable });
        var right = new Changes(world);
        grid.Put(right, GridSlot.Right);
        Assert.Equal(
            [new Command.SetState(Id(1), WindowState.Normal) { Transition = Crossfade },
             new Command.Place(Id(1), R(960, 30, 960, 1050)) { Transition = Crossfade }],
            right.Commands);

        var none = new Changes(Desk());
        grid.Put(none, GridSlot.Left);
        grid.Restore(none);
        Assert.Empty(none.Commands);
    }

    /// <summary>
    /// CP-M4-4 R2-3: a window maximized by the middle slot, then put into another slot, goes back
    /// where it was before the maximize (Wayfire's way: Mod+Up, Mod+Right, Mod+Down).
    /// </summary>
    [Fact]
    public void AWindowMaximizedThenPutIntoASlotGoesBackWhereItWasBefore()
    {
        var grid = new Grid(Crossfade);
        var world = DeskWith(1);
        var before = In(world, 1).Rect;

        var center = new Changes(world);
        grid.Put(center, GridSlot.Center);
        var maximized = Edited(world, 1, w => w with { State = WindowState.Maximized, Rect = Usable });
        var right = new Changes(maximized);
        grid.Put(right, GridSlot.Right);
        Assert.Equal(
            [new Command.SetState(Id(1), WindowState.Normal) { Transition = Crossfade },
             new Command.Place(Id(1), R(960, 30, 960, 1050)) { Transition = Crossfade }],
            right.Commands);

        var inSlot = Edited(world, 1, w => w with { State = WindowState.Normal, Rect = R(960, 30, 960, 1050) });
        var back = new Changes(inSlot);
        grid.Restore(back);
        Assert.Equal([new Command.Place(Id(1), before) { Transition = Crossfade }], back.Commands);
    }

    /// <summary>
    /// CP-M4-4 R2-3: the place a middle slot remembered goes with the restore of the maximize, so a
    /// later slot of the window, moved meanwhile, goes back where it was moved to.
    /// </summary>
    [Fact]
    public void AMaximizeRestoredForgetsThePlaceItRemembered()
    {
        var grid = new Grid(Crossfade);
        var world = DeskWith(1);

        var center = new Changes(world);
        grid.Put(center, GridSlot.Center);
        var maximized = Edited(world, 1, w => w with { State = WindowState.Maximized, Rect = Usable });
        var unmaximize = new Changes(maximized);
        grid.Restore(unmaximize);
        Assert.Equal([new Command.SetState(Id(1), WindowState.Normal) { Transition = Crossfade }], unmaximize.Commands);

        var moved = R(500, 400, 400, 300);
        var elsewhere = Edited(world, 1, w => w with { Rect = moved });
        var left = new Changes(elsewhere);
        grid.Put(left, GridSlot.Left);
        var inSlot = Edited(world, 1, w => w with { Rect = R(0, 30, 960, 1050) });
        var back = new Changes(inSlot);
        grid.Restore(back);
        Assert.Equal([new Command.Place(Id(1), moved) { Transition = Crossfade }], back.Commands);
    }

    /// <summary>
    /// The place a middle slot remembered holds only while that maximize lasts: a window taken out
    /// of it without the grid (its client, a drag) and moved, then put into a slot, goes back where
    /// it was moved to.
    /// </summary>
    [Fact]
    public void AMaximizeEndedWithoutTheGridForgetsThePlaceItRemembered()
    {
        var grid = new Grid(Crossfade);
        var world = DeskWith(1);

        var center = new Changes(world);
        grid.Put(center, GridSlot.Center);

        var moved = R(500, 400, 400, 300);
        var elsewhere = Edited(world, 1, w => w with { State = WindowState.Normal, Rect = moved });
        var left = new Changes(elsewhere);
        grid.Put(left, GridSlot.Left);
        var inSlot = Edited(world, 1, w => w with { Rect = R(0, 30, 960, 1050) });
        var back = new Changes(inSlot);
        grid.Restore(back);
        Assert.Equal([new Command.Place(Id(1), moved) { Transition = Crossfade }], back.Commands);

        var again = new Changes(elsewhere);
        grid.Put(again, GridSlot.Center);
        var unmaximized = new Changes(Edited(world, 1, w => w with { Rect = R(10, 10, 400, 300) }));
        grid.Restore(unmaximized);
        Assert.Empty(unmaximized.Commands);
    }

    /// <summary>A window on the second output goes into a slot of that output.</summary>
    [Fact]
    public void AWindowGoesIntoASlotOfItsOwnOutput()
    {
        var grid = new Grid(Crossfade);
        var world = Edited(DeskWith(1), 1, w => w with { Rect = R(2000, 100, 400, 300), Output = new OutputId(1) });
        var bottom = new Changes(world);
        grid.Put(bottom, GridSlot.Bottom);
        Assert.Equal([new Command.Place(Id(1), R(1920, 527, 1280, 497)) { Transition = Crossfade }], bottom.Commands);
    }

    /// <summary>
    /// The default policy of stage 2 binds Wayfire's grid keys (the user's: Mod with the arrows,
    /// and with the keypad's digits by their keycodes, whatever Num Lock says) with the crossfade
    /// of 300 ms on the circle; stage 1 keeps FloatingPolicy's Mod+Up and Mod+Down.
    /// </summary>
    [Fact]
    public void TheDefaultPolicyOfStage2BindsWayfiresGridKeys()
    {
        var bindings = DefaultPolicy.Create(Stage2).Connected(DeskWith(1))
            .OfType<Command.SetBindings>().Single().Bindings;
        string[] keys =
        [
            "Mod+Up", "Mod+Down", "Mod+Left", "Mod+Right",
            "Mod+code:79", "Mod+code:80", "Mod+code:81", "Mod+code:83", "Mod+code:84",
            "Mod+code:85", "Mod+code:87", "Mod+code:88", "Mod+code:89", "Mod+code:90",
        ];
        foreach (var key in keys)
            Assert.IsType<BindingAction.Callback>(Assert.Single(bindings, b => b.Spec == key).Action);

        var policy = DefaultPolicy.Create(Stage2);
        var world = DeskWith(1);
        uint Callback(string spec) =>
            ((BindingAction.Callback)policy.Connected(world).OfType<Command.SetBindings>().Single().Bindings.Single(b => b.Spec == spec).Action).Id;
        var left = ((Reply.Run)policy.Decide(world, new Request.Binding(Callback("Mod+Left"))).Reply).Commands;
        Assert.Contains(new Command.Place(Id(1), R(0, 30, 960, 1050)) { Transition = Crossfade }, left);

        var stage1 = DefaultPolicy.Create(new PolicyContext { Log = TextWriter.Null }).Connected(DeskWith(1))
            .OfType<Command.SetBindings>().Single().Bindings;
        Assert.IsType<BindingAction.OnFocused>(Assert.Single(stage1, b => b.Spec == "Mod+Up").Action);
        Assert.DoesNotContain(stage1, b => b.Spec == "Mod+code:79");
    }
}
