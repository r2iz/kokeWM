// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;

namespace Koke.Policy.Tests;

/// <summary>
/// A taskbar's restore of a minimized window (judgment-log 148): kokeWM finishes an allowed one as
/// an activate, for every stage from 3, so the SDK follows it as it follows an activation: the
/// window's workspace is shown along, one switch (the SDK's), as for a taskbar's activate. With
/// the default policy and with a builder shaped as a user's policy (its own activation rule, the
/// windows going home and the workspaces, no rule for the taskbars), at stage 5.
/// </summary>
public class TaskbarRestoreTests
{
    static readonly PolicyContext Stage5 = new() { ProtocolVersion = 5, Log = TextWriter.Null };

    static PolicyBuilder UserShaped() => new PolicyBuilder(Stage5)
        .AllowActivation(Activation.FromFocused)
        .ReturnWindowsHome()
        .Workspaces(4, 3, "Ctrl+Mod", "Ctrl+Shift+Mod");

    /// <summary>The policy with the world its opening leaves of <see cref="Tier2SdkTests.TwoOutputs"/>.</summary>
    static (IPolicy Policy, World World) Opened(IPolicy policy)
    {
        var start = Tier2SdkTests.TwoOutputs();
        return (policy, Tier2SdkTests.Applied(start, policy.Connected(start)));
    }

    /// <summary>Both policies, each with the world its opening leaves.</summary>
    static IEnumerable<(string Name, IPolicy Policy, World World)> Policies()
    {
        var (defaults, world) = Tier2SdkTests.Opened(Tier2SdkTests.TwoOutputs(), Stage5);
        yield return ("default", defaults, world);
        var (user, opened) = Opened(UserShaped().Build());
        yield return ("user-shaped", user, opened);
    }

    /// <summary>A group of the first output's monitor that the output does not show (the workspace at cell (2, 0)).</summary>
    static GroupId OtherWorkspace(World world) =>
        world.Groups.Single(g => g.Output!.Connector == "DP-0" && g.Cell == new GridCell(2, 0)).Id;

    static Request.Toplevel Asking(uint window, ToplevelAction action) => new(Id(window), action);

    static string Along(Decision decision) => $"[{string.Join(", ", decision.Along)}]";

    /// <summary>
    /// A restore of a minimized window in a workspace its output does not show is allowed with the
    /// switch to that workspace along, once, and with what an activate of it brings.
    /// </summary>
    [Fact]
    public void ARestoreIntoAHiddenWorkspaceSwitchesToIt()
    {
        foreach (var (name, policy, opened) in Policies())
        {
            var other = OtherWorkspace(opened);
            var world = Edited(opened, 2, w => w with { Group = other, Minimized = true });
            var restore = policy.DecideToplevel(world, Asking(2, new ToplevelAction.SetMinimized(false)));
            var activate = policy.DecideToplevel(world, Asking(2, new ToplevelAction.Activate()));
            Assert.Equal(new Reply.Allow(true), restore.Reply);
            Assert.True(restore.Along.Contains(new Command.ActivateGroup(new OutputId(0), other)), $"{name}: no switch along {Along(restore)}");
            Assert.Single(restore.Along.OfType<Command.ActivateGroup>());
            Assert.Equal(activate, restore);
        }
    }

    /// <summary>A restore of a minimized window of the workspace its output shows is allowed with no switch along.</summary>
    [Fact]
    public void ARestoreInTheShownWorkspaceSwitchesNothing()
    {
        foreach (var (name, policy, opened) in Policies())
        {
            var world = Edited(opened, 2, w => w with { Minimized = true });
            var restore = policy.DecideToplevel(world, Asking(2, new ToplevelAction.SetMinimized(false)));
            Assert.Equal(new Reply.Allow(true), restore.Reply);
            Assert.False(restore.Along.Any(c => c is Command.ActivateGroup), $"{name}: a switch along {Along(restore)}");
        }
    }

    /// <summary>
    /// Only the restore of a window the world shows minimized is followed as an activation: a
    /// restore of a window that is not (kokeWM never asks one) and a minimize bring along what a
    /// request that activates nothing brings (a close's), also for a window of a hidden workspace.
    /// </summary>
    [Fact]
    public void OnlyARestoreOfAMinimizedWindowIsFollowedAsAnActivation()
    {
        foreach (var (name, policy, opened) in Policies())
        {
            var other = OtherWorkspace(opened);
            var shown = Edited(opened, 2, w => w with { Group = other });
            var minimized = Edited(opened, 2, w => w with { Group = other, Minimized = true });
            (World World, ToplevelAction Action)[] cases =
            [
                (shown, new ToplevelAction.SetMinimized(false)),
                (shown, new ToplevelAction.SetMinimized(true)),
                (minimized, new ToplevelAction.SetMinimized(true)),
            ];
            foreach (var (world, action) in cases)
            {
                var decision = policy.DecideToplevel(world, Asking(2, action));
                var closing = policy.DecideToplevel(world, Asking(2, new ToplevelAction.Close()));
                Assert.Equal(new Reply.Allow(true), decision.Reply);
                Assert.True(closing.Along.SequenceEqual(decision.Along), $"{name}: {action} brings {Along(decision)}, a close {Along(closing)}");
            }
        }
    }

    /// <summary>A restore the policy refuses is not followed as an activation: nothing along but what a refused close brings.</summary>
    [Fact]
    public void ARefusedRestoreIsNotFollowed()
    {
        var (policy, opened) = Opened(UserShaped().AllowToplevel((_, _) => false).Build());
        var world = Edited(opened, 2, w => w with { Group = OtherWorkspace(opened), Minimized = true });
        var restore = policy.DecideToplevel(world, Asking(2, new ToplevelAction.SetMinimized(false)));
        Assert.Equal(new Reply.Allow(false), restore.Reply);
        Assert.Equal(policy.DecideToplevel(world, Asking(2, new ToplevelAction.Close())).Along, restore.Along);
        Assert.DoesNotContain(restore.Along, c => c is Command.ActivateGroup);
    }

    /// <summary><see cref="IPolicy.Decide"/> hands a taskbar's restore to <see cref="IPolicy.DecideToplevel"/>.</summary>
    [Fact]
    public void DecideAnswersARestoreAsDecideToplevel()
    {
        foreach (var (_, policy, opened) in Policies())
        {
            var world = Edited(opened, 2, w => w with { Group = OtherWorkspace(opened), Minimized = true });
            var restore = Asking(2, new ToplevelAction.SetMinimized(false));
            Assert.Equal(policy.DecideToplevel(world, restore), policy.Decide(world, restore));
        }
    }
}
