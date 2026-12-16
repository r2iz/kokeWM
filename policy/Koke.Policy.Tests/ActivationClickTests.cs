// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// A token made with the click the user just made (stage 5, the fifth amendment of its freeze
/// candidate; judgment-log 148): the press kokeWM tells of a client's token, as the SDK's token
/// reads it, and <see cref="Activation.FromFocusedOrClicked"/>, the rule a user may choose so that
/// a notification or a panel they just clicked hands the focus on (the default stays
/// <see cref="Activation.FromFocused"/>).
/// </summary>
public class ActivationClickTests
{
    static PolicyContext Stage(uint version) => new() { ProtocolVersion = version, Log = TextWriter.Null };

    static W.Request Activate(W.ActivationToken? token) => new()
    {
        Seq = 2,
        BudgetMs = 100,
        Activate = new W.Activate { Id = new W.PolicyWindowId { Index = 1 }, Token = token, Source = W.ActivationSource.Client },
    };

    static ActivationToken TokenOf(W.Request request) => ((Request.Activate)WireMapping.ToSdk(request)!).Token;

    /// <summary>
    /// The press kokeWM tells of a token is the SDK token's; a token without it, or no token (a
    /// kokeWM below stage 5 never tells it), was not made with a press.
    /// </summary>
    [Fact]
    public void TheTokensPressIsMapped()
    {
        Assert.Equal(new ActivationToken(false) { FromPress = true }, TokenOf(Activate(new W.ActivationToken { FromPress = true })));
        Assert.Equal(new ActivationToken(true) { FromPress = true }, TokenOf(Activate(new W.ActivationToken { FromFocused = true, FromPress = true })));
        Assert.Equal(new ActivationToken(true), TokenOf(Activate(new W.ActivationToken { FromFocused = true })));
        Assert.Equal(new ActivationToken(false), TokenOf(Activate(null)));
    }

    /// <summary>
    /// FOCUS#7 (chapter 151): a token's equality takes its press too, as a record's takes every
    /// property, so a rule that compares the whole token with one it makes tells a clicked token
    /// from one that was not clicked; its deconstruction and <c>with</c> work as before the press.
    /// </summary>
    [Fact]
    public void ATokensEqualityTakesItsPress()
    {
        var clicked = new ActivationToken(true) { FromPress = true };
        Assert.NotEqual(new ActivationToken(true), clicked);
        Assert.False(clicked == new ActivationToken(true));
        clicked.Deconstruct(out var fromFocused);
        Assert.True(fromFocused);
        var unfocused = clicked with { FromFocused = false };
        Assert.True(unfocused.FromPress);
        Assert.Equal(new ActivationToken(false) { FromPress = true }, unfocused);
    }

    /// <summary>A client's activation of window <paramref name="window"/> with a token made with a click, not by the client that held the keyboard.</summary>
    static Request.Activate Clicked(uint window) => new(Id(window), new ActivationToken(false) { FromPress = true });

    /// <summary>A group of the first output's monitor that the output does not show (the workspace at cell (2, 0)).</summary>
    static GroupId OtherWorkspace(World world) =>
        world.Groups.Single(g => g.Output!.Connector == "DP-0" && g.Cell == new GridCell(2, 0)).Id;

    /// <summary>Whether <paramref name="decision"/> brings a window to the user along with its answer.</summary>
    static bool Brings(Decision decision) =>
        decision.Along.Any(c => c is Command.Focus or Command.Raise or Command.SetMinimized or Command.ActivateGroup);

    /// <summary>
    /// The user's pick in an overview or a switcher, and a client that held the keyboard or whose
    /// token was made with the click the user just made on it, may activate a window; a client
    /// with neither may not.
    /// </summary>
    [Theory]
    [InlineData(ActivationSource.Client, false, false, false)]
    [InlineData(ActivationSource.Client, true, false, true)]
    [InlineData(ActivationSource.Client, false, true, true)]
    [InlineData(ActivationSource.Client, true, true, true)]
    [InlineData(ActivationSource.Overview, false, false, true)]
    [InlineData(ActivationSource.Switcher, false, false, true)]
    public void FromFocusedOrClickedAlsoAllowsAClientTheUserJustClicked(ActivationSource source, bool fromFocused, bool fromPress, bool allowed)
    {
        var request = new Request.Activate(Id(2), new ActivationToken(fromFocused) { FromPress = fromPress }) { Source = source };
        Assert.Equal(allowed, Activation.FromFocusedOrClicked(Tier2SdkTests.TwoOutputs(), request));
    }

    /// <summary>
    /// A policy of stage 5 with the rule lets a notification the user clicked activate a window of
    /// a workspace its output does not show, and shows that workspace along, as for any allowed
    /// activation.
    /// </summary>
    [Fact]
    public void UnderTheRuleAClickedTokenActivatesAWindowOfAHiddenWorkspace()
    {
        var policy = new PolicyBuilder(Stage(5))
            .AllowActivation(Activation.FromFocusedOrClicked)
            .ReturnWindowsHome()
            .Workspaces(4, 3, "Ctrl+Mod", "Ctrl+Shift+Mod")
            .Build();
        var start = Tier2SdkTests.TwoOutputs();
        var opened = Tier2SdkTests.Applied(start, policy.Connected(start));
        var other = OtherWorkspace(opened);
        var world = Edited(opened, 2, w => w with { Group = other });
        var decision = policy.Decide(world, Clicked(2));
        Assert.Equal(new Reply.Allow(true), decision.Reply);
        Assert.Contains(new Command.ActivateGroup(new OutputId(0), other), decision.Along);
    }

    /// <summary>
    /// The default stays <see cref="Activation.FromFocused"/>: a token made with a click alone is
    /// refused by that rule, by a policy that names no rule and by the default policy, with nothing
    /// along, also for a window of a hidden workspace.
    /// </summary>
    [Fact]
    public void TheDefaultStillRefusesATokenMadeWithAClickAlone()
    {
        var desk = Tier2SdkTests.TwoOutputs();
        Assert.False(Activation.FromFocused(desk, Clicked(2)));
        var unnamed = new PolicyBuilder(Stage(5)).Build().Decide(desk, Clicked(2));
        Assert.Equal(new Decision(new Reply.Allow(false)), unnamed);
        var (defaults, opened) = Tier2SdkTests.Opened(desk, Stage(5));
        var hidden = Edited(opened, 2, w => w with { Group = OtherWorkspace(opened) });
        foreach (var world in new[] { opened, hidden })
        {
            var decision = defaults.Decide(world, Clicked(2));
            Assert.Equal(new Reply.Allow(false), decision.Reply);
            Assert.False(Brings(decision), $"something along the refusal: [{string.Join(", ", decision.Along)}]");
        }
    }

    /// <summary>
    /// Whenever kokeWM does not tell the press (below stage 5 its tier gate clears it, and an older
    /// kokeWM never sets it), the rule is <see cref="Activation.FromFocused"/>: a policy of stage 4
    /// with it allows the tokens of the client that held the keyboard alone.
    /// </summary>
    [Fact]
    public void WithoutThePressTheRuleIsFromFocused()
    {
        var policy = new PolicyBuilder(Stage(4)).AllowActivation(Activation.FromFocusedOrClicked).Build();
        var world = Tier2SdkTests.TwoOutputs();
        foreach (bool fromFocused in new[] { false, true })
        {
            var request = (Request.Activate)WireMapping.ToSdk(Activate(new W.ActivationToken { FromFocused = fromFocused }))!;
            Assert.Equal(Activation.FromFocused(world, request), Activation.FromFocusedOrClicked(world, request));
            Assert.Equal(new Reply.Allow(fromFocused), policy.Decide(world, request).Reply);
        }
    }
}
