// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Wire.V1;
using static Koke.Policy.Tests.Worlds;
using IPolicy = Koke.Policy.Sdk.IPolicy;
using PolicyBuilder = Koke.Policy.Sdk.PolicyBuilder;

namespace Koke.Policy.Tests;

/// <summary>The window cycle of <see cref="PolicyBuilder.CycleWindows"/>, with the windows the policy hid or without them.</summary>
public class CycleTests
{
    static List<Command> Press(IPolicy policy, World world, uint callback)
    {
        var reply = policy.Decide(world, Binding(callback));
        Apply(world, reply.Commands.Commands_);
        return [.. reply.Commands.Commands_];
    }

    static void Release(IPolicy policy, World world) =>
        Assert.Empty(policy.Notify(world, new Event { ModifiersReleased = new Empty() }));

    static World WithMinimizedAndHidden()
    {
        var world = DeskWith(1, 2, 3);
        In(world, 2).Minimized = true;
        In(world, 3).HiddenByPolicy = true;
        return world;
    }

    [Fact]
    public void TheCycleShowsMinimizedAndHiddenWindowsWhileOnThem()
    {
        var policy = new PolicyBuilder().CycleWindows("Alt+Tab", "Alt+Shift+Tab").Build();
        var world = WithMinimizedAndHidden();

        Assert.Equal([Minimized(2, false), Raise(2), Focus(2)], Press(policy, world, 1));
        Assert.Equal([Minimized(2, true), Visible(3, true), Raise(3), Focus(3)], Press(policy, world, 1));
        Release(policy, world);

        Assert.False(In(world, 3).Minimized || In(world, 3).HiddenByPolicy);
        Assert.True(In(world, 2).Minimized);
        Assert.Equal(Id(3), world.WindowFocus);
    }

    [Fact]
    public void ACycleWithoutHiddenWindowsLeavesOutTheWindowsThePolicyHid()
    {
        var policy = new PolicyBuilder().CycleWindows("Alt+Tab", "Alt+Shift+Tab", includeHidden: false).Build();
        var world = WithMinimizedAndHidden();

        Assert.Equal([Minimized(2, false), Raise(2), Focus(2)], Press(policy, world, 1));
        Assert.Equal([Minimized(2, true), Raise(1), Focus(1)], Press(policy, world, 1));
        Assert.Equal([Minimized(2, false), Raise(2), Focus(2)], Press(policy, world, 2));
        Release(policy, world);
        Assert.True(In(world, 3).HiddenByPolicy);
    }
}
