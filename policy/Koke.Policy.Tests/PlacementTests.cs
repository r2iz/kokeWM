// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;

namespace Koke.Policy.Tests;

/// <summary>The placement helpers, on the window being managed.</summary>
public class PlacementTests
{
    static (double X, double Y)? Where(Placement placement, World world, ManageHints hints) =>
        placement.Where(new NewWindow(world, Id(99), hints));

    static ManageHints Sized(double width, double height, WindowId? parent = null) =>
        Hints() with { Size = new Size(width, height), Parent = parent };

    [Fact]
    public void AtIsWhereItSays()
    {
        Assert.Equal((12.0, 34.0), Where(Placement.At(12, 34), Desk(), Hints()));
    }

    /// <summary>Neither the pointer nor the focus on a virtual output, whose picture others see, takes a new window there.</summary>
    [Fact]
    public void ANewWindowGoesOnNoVirtualOutputUnasked()
    {
        var world = DeskWith(1);
        var shared = world.Outputs[0] with { Identity = new HeadIdentity { Make = "kokeWM", Model = "Virtual", Connector = "VIRTUAL-1" } };
        world = world with { Outputs = [shared, world.Outputs[1]] };
        Assert.Equal(1u, new NewWindow(world, Id(99), Hints()).Output?.Id.Value);

        world = world with { Pointer = new Point(-5, -5) };
        Assert.Equal(1u, new NewWindow(world, Id(99), Hints()).Output?.Id.Value);
        Assert.Null(new NewWindow(world with { Outputs = [shared] }, Id(99), Hints()).Output);
    }

    [Fact]
    public void ANewWindowGoesOnTheOutputUnderThePointerElseTheFocusedWindowsElseTheFirst()
    {
        var world = Desk() with { Pointer = new Point(2500, 500) };
        Assert.Equal(1u, new NewWindow(world, Id(99), Hints()).Output?.Id.Value);

        world = Adding(world with { Pointer = new Point(-5, -5) }, Window(1, R(2000, 100, 400, 300)) with { Output = new OutputId(1) })
            with { WindowFocus = Id(1) };
        Assert.Equal(1u, new NewWindow(world, Id(99), Hints()).Output?.Id.Value);

        world = world with { WindowFocus = null };
        Assert.Equal(0u, new NewWindow(world, Id(99), Hints()).Output?.Id.Value);

        world = world with { Outputs = [] };
        Assert.Null(new NewWindow(world, Id(99), Hints()).Output);
        Assert.Null(Where(Placement.Cascade(), world, Hints()));
        Assert.Null(Where(Placement.Centered(), world, Hints()));
    }

    [Fact]
    public void CenteredIsTheMiddleOfTheUsablePartOrOfItsQuarterWithoutASize()
    {
        Assert.Equal((860.0, 505.0), Where(Placement.Centered(), Desk(), Sized(200, 100)));
        Assert.Equal((480.0, 292.5), Where(Placement.Centered(), Desk(), Hints()));
    }

    [Fact]
    public void OverParentIsTheMiddleOfTheParentOrAStepIntoItWithoutASize()
    {
        var world = Adding(Desk(), Window(1, R(300, 200, 800, 600)));
        Assert.Equal((600.0, 450.0), Where(Placement.OverParent(), world, Sized(200, 100, Id(1))));
        var dialog = Hints() with { Parent = Id(1) };
        Assert.Equal((332.0, 232.0), Where(Placement.OverParent(), world, dialog));
        Assert.Equal((310.0, 210.0), Where(Placement.OverParent(step: 10), world, dialog));
        Assert.Null(Where(Placement.OverParent(), world, Hints()));
        Assert.Null(Where(Placement.OverParent(), world, dialog with { Parent = Id(7) }));
    }

    [Fact]
    public void OrTakesTheFirstPlacementThatApplies()
    {
        var placement = Placement.OverParent().Or(Placement.At(1, 2)).Or(Placement.At(3, 4));
        Assert.Equal((1.0, 2.0), Where(placement, Desk(), Hints()));
    }

    [Fact]
    public void ACustomPlacementSeesTheNewWindow()
    {
        var byAppId = new Placement(w => w.AppId == "foot" ? (w.Output!.Usable.X + 5, 0) : null);
        Assert.Equal((5.0, 0.0), Where(byAppId, Desk(), Hints("foot")));
        Assert.Null(Where(byAppId, Desk(), Hints("mpv")));
    }

    /// <summary>Window <paramref name="n"/>, placed by <paramref name="placement"/>, added to <paramref name="world"/>, in front.</summary>
    static World MapNew(Placement placement, World world, uint n, double width, double height)
    {
        var (x, y) = Where(placement, world, Hints())!.Value;
        return world with { Windows = [.. world.Windows, Window(n, R(x, y, width, height))], Stack = [Id(n), .. world.Stack] };
    }

    [Fact]
    public void NewWindowsCascadeFromTheTopLeftOfTheUsablePart()
    {
        var cascade = Placement.Cascade();
        var world = Desk();
        world = MapNew(cascade, world, 1, 400, 300);
        world = MapNew(cascade, world, 2, 400, 300);
        world = MapNew(cascade, world, 3, 400, 300);
        Assert.Equal([(0.0, 30.0), (32.0, 62.0), (64.0, 94.0)], world.Windows.Select(w => (w.Rect.X, w.Rect.Y)));

        world = world with { Windows = [.. world.Windows.Where(w => w.Id != Id(2))] };
        Assert.Equal((32.0, 62.0), Where(cascade, world, Hints()));
        Assert.Equal((10.0, 40.0), Where(Placement.Cascade(step: 10), world, Hints()));
    }

    /// <summary>A window the policy hid (on a workspace not shown, say) takes no step; a minimized one does.</summary>
    [Fact]
    public void AWindowThePolicyHidTakesNoStepOfTheCascade()
    {
        var world = Desk() with
        {
            Windows = [Window(1, R(0, 30, 400, 300)) with { HiddenByPolicy = true }, Window(2, R(32, 62, 400, 300)) with { Minimized = true }],
        };
        Assert.Equal((0.0, 30.0), Where(Placement.Cascade(), world, Hints()));
        world = world with { Windows = [.. world.Windows, Window(3, R(0, 30, 400, 300))] };
        Assert.Equal((64.0, 94.0), Where(Placement.Cascade(), world, Hints()));
    }

    /// <summary>
    /// The cascade starts over when the next step would not fit: by the client's size when it chose
    /// one, else as if the window took half of each way.
    /// </summary>
    [Fact]
    public void TheCascadeStartsOverWhereTheWindowWouldNotFit()
    {
        var cascade = Placement.Cascade();
        var world = Desk();
        for (uint n = 0; n < 17; n++) world = MapNew(cascade, world, n, 100, 100);
        // Half of 1050 is 525: step 16 ends at 30 + 512 + 525 = 1067, step 17 past 1080.
        Assert.Equal((0.0, 30.0), Where(cascade, world, Hints()));

        var first = world.Windows.Single(w => w.Id == Id(0));
        var without = world with { Windows = [.. world.Windows.Where(w => w != first)] };
        Assert.Equal((0.0, 30.0), Where(cascade, without, Sized(100, 100)));
        world = without with { Windows = [.. without.Windows, first] };
        Assert.Equal((544.0, 574.0), Where(cascade, world, Sized(100, 100)));
    }
}
