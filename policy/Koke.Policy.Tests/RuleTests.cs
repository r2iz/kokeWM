// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.RegularExpressions;
using Koke.Policy.Host;
using Koke.Policy.Wire.V1;
using static Koke.Policy.Tests.Worlds;
using IPolicy = Koke.Policy.Sdk.IPolicy;
using Placement = Koke.Policy.Sdk.Placement;
using PolicyBuilder = Koke.Policy.Sdk.PolicyBuilder;
using Sdk = Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>The window rules of a <see cref="PolicyBuilder"/>: how a new window starts.</summary>
public class RuleTests
{
    static ManageReply Decide(IPolicy policy, World world, ManageHints hints) =>
        policy.Decide(world, Manage(hints)).Manage;

    // `hints` as the SDK reads them.
    static Sdk.ManageHints SdkHints(ManageHints hints) =>
        ((Sdk.Request.Manage)WireMapping.ToSdk(new Request { Manage = new Manage { Hints = hints } })!).Hints;

    static ManageReply Reply(double x, double y, WindowState state = WindowState.Normal, bool focus = true,
        DecorationMode decoration = DecorationMode.Client, Size? size = null) =>
        new() { X = x, Y = y, State = state, Focus = focus, Decoration = decoration, Size = size };

    [Fact]
    public void WithoutRulesANewWindowCascadesTakesTheFocusAndDecoratesItself()
    {
        Assert.Equal(Reply(0, 30), Decide(new PolicyBuilder().Build(), Desk(), Hints()));
    }

    [Fact]
    public void WithoutRulesAWindowStartsInTheStateItsClientAskedFor()
    {
        var hints = Hints();
        hints.Requested = WindowState.Fullscreen;
        Assert.Equal(WindowState.Fullscreen, Decide(new PolicyBuilder().Build(), Desk(), hints).State);
        hints.Requested = WindowState.Unspecified;
        Assert.Equal(WindowState.Normal, Decide(new PolicyBuilder().Build(), Desk(), hints).State);
    }

    [Fact]
    public void ARuleMatchesByAppId()
    {
        var policy = new PolicyBuilder()
            .Rule(w => w.AppId == "mpv", r => r.State(Sdk.WindowState.Fullscreen).Focus(false).Decoration(Sdk.DecorationMode.Server))
            .Build();
        Assert.Equal(Reply(0, 30, WindowState.Fullscreen, focus: false, DecorationMode.Server),
            Decide(policy, Desk(), Hints("mpv")));
        Assert.Equal(Reply(0, 30), Decide(policy, Desk(), Hints("foot")));
    }

    [Fact]
    public void ARuleMatchesByTitle()
    {
        var pip = new Regex("^Picture-in-Picture$");
        var policy = new PolicyBuilder()
            .Rule(w => pip.IsMatch(w.Title), r => r.Place(Placement.At(1500, 800)).Size(320, 180).NoFocus())
            .Build();
        Assert.Equal(Reply(1500, 800, focus: false, size: new Size { Width = 320, Height = 180 }),
            Decide(policy, Desk(), Hints("firefox", "Picture-in-Picture")));
        Assert.Equal(Reply(0, 30), Decide(policy, Desk(), Hints("firefox", "Mozilla Firefox")));
    }

    [Fact]
    public void ARuleMatchesByParent()
    {
        var world = DeskWith(1);
        In(world, 1).AppId = "gimp";
        var hints = Hints("gimp");
        hints.Parent = Id(1);
        var policy = new PolicyBuilder().Rule(w => w.Parent?.AppId == "gimp", r => r.Maximized())
            .Build();
        Assert.Equal(WindowState.Maximized, Decide(policy, world, hints).State);
        Assert.Equal(WindowState.Normal, Decide(policy, world, Hints("gimp")).State);
        Assert.True(new Sdk.NewWindow(WireMapping.ToSdk(world), SdkId(99), SdkHints(hints)).IsDialog);
        Assert.False(new Sdk.NewWindow(WireMapping.ToSdk(world), SdkId(99), SdkHints(Hints("gimp"))).IsDialog);
    }

    [Fact]
    public void EveryMatchingRuleAppliesInOrderAndTheLaterOneWins()
    {
        var policy = new PolicyBuilder()
            .Rule(_ => true, r => r.Fullscreen().Decoration(Sdk.DecorationMode.Server))
            .Rule(w => w.AppId == "foot", r => r.State(Sdk.WindowState.Normal))
            .Rule(w => w.AppId == "none", r => r.NoFocus())
            .Build();
        Assert.Equal(Reply(0, 30, WindowState.Normal, decoration: DecorationMode.Server), Decide(policy, Desk(), Hints("foot")));
        Assert.Equal(Reply(0, 30, WindowState.Fullscreen, decoration: DecorationMode.Server), Decide(policy, Desk(), Hints("mpv")));
    }

    [Fact]
    public void ARulesPlacementThatDoesNotApplyFallsBackToThePolicysPlacement()
    {
        var policy = new PolicyBuilder()
            .Place(Placement.At(70, 80))
            .Rule(_ => true, r => r.Place(Placement.OverParent()))
            .Build();
        Assert.Equal(Reply(70, 80), Decide(policy, Desk(), Hints()));
    }

    [Fact]
    public void ThePlacementSeesTheSizeARuleGives()
    {
        var policy = new PolicyBuilder()
            .Place(Placement.Centered())
            .Rule(_ => true, r => r.Size(920, 450))
            .Build();
        var reply = Decide(policy, Desk(), Hints());
        Assert.Equal((500.0, 330.0), (reply.X, reply.Y));
    }

    [Fact]
    public void WithoutAnyPlacementThatAppliesTheWindowGoesToTheOrigin()
    {
        var policy = new PolicyBuilder().Place(Placement.OverParent())
            .Build();
        Assert.Equal(Reply(0, 0), Decide(policy, Desk(), Hints()));
    }

    [Fact]
    public void ABuiltPolicyNoLongerTakesRules()
    {
        var builder = new PolicyBuilder();
        builder.Build();
        Assert.Throws<InvalidOperationException>(() => builder.Rule(_ => true, r => r.NoFocus()));
        Assert.Throws<InvalidOperationException>(() => builder.Build());
    }
}
