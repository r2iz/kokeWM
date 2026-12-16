// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Default;
using Koke.Policy.Wire.V1;
using static Koke.Policy.Tests.Worlds;
using IPolicy = Koke.Policy.Sdk.IPolicy;
using Sdk = Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>
/// The default policy behaves as kokeWM's built-in FloatingPolicy (koke-policy's floating.rs), and
/// has workspaces (<see cref="WorkspaceTests"/>).
/// </summary>
public class DefaultPolicyTests
{
    static ManageReply ManageOf(IPolicy policy, World world, ManageHints hints) => policy.Decide(world, Manage(hints)).Manage;

    static (double, double) At(ManageReply reply) => (reply.X, reply.Y);

    /// <summary>
    /// One press of the binding with <paramref name="callback"/>: its commands, applied to
    /// <paramref name="world"/>, but the workspaces' tags (<see cref="WorkspaceTests"/>).
    /// </summary>
    static List<Command> Press(IPolicy policy, World world, uint callback)
    {
        var reply = policy.Decide(world, Binding(callback));
        Assert.Equal(Reply.KindOneofCase.Commands, reply.KindCase);
        Apply(world, reply.Commands.Commands_);
        return Untagged(reply.Commands.Commands_);
    }

    static void ReleaseAlt(IPolicy policy, World world) =>
        Assert.Empty(Untagged(policy.Notify(world, new Event { ModifiersReleased = new Empty() })));

    /// <summary>The callbacks the default declares, by their keys.</summary>
    static uint Callback(IPolicy policy, string keys) =>
        policy.Opening().Single().SetBindings.Bindings.Single(b => b.Spec == keys).Action.Callback.Value;

    static uint Forward(IPolicy policy) => Callback(policy, "Alt+Tab");

    static uint Backward(IPolicy policy) => Callback(policy, "Alt+Shift+Tab");

    [Fact]
    public void ANewWindowCascadesBelowThePanelTakesTheFocusAndDecoratesItself()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = Desk();
        Assert.Equal(new ManageReply { X = 0, Y = 30, State = WindowState.Normal, Focus = true, Decoration = DecorationMode.Client },
            ManageOf(policy, world, Hints()));
        world.Windows.Add(Window(1, R(0, 30, 400, 300)));
        world.Stack.Add(Id(1));
        Assert.Equal((32.0, 62.0), At(ManageOf(policy, world, Hints())));
#pragma warning disable CS0612 // version 1's world says where the pointer is
        world.Pointer = new Point { X = 2500, Y = 500 };
#pragma warning restore CS0612
        Assert.Equal((1920.0, 30.0), At(ManageOf(policy, world, Hints())));
    }

    [Fact]
    public void ADialogGoesOverTheMiddleOfItsParent()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = Desk();
        world.Windows.Add(Window(1, R(300, 200, 800, 600)));
        world.Stack.Add(Id(1));
        var dialog = Hints();
        dialog.Parent = Id(1);
        dialog.Size = new Size { Width = 200, Height = 100 };
        Assert.Equal((600.0, 450.0), At(ManageOf(policy, world, dialog)));
        dialog.Size = null;
        Assert.Equal((332.0, 232.0), At(ManageOf(policy, world, dialog)));
    }

    [Fact]
    public void AWindowStartsInTheStateItsClientAskedFor()
    {
        var hints = Hints();
        hints.Requested = WindowState.Fullscreen;
        Assert.Equal(WindowState.Fullscreen, ManageOf(DefaultPolicy.Create(new Sdk.PolicyContext()), Desk(), hints).State);
    }

    [Fact]
    public void OnlyAClientWithTheKeyboardActivatesAWindow()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = DeskWith(1, 2);
        Assert.Equal(new Reply { Allow = true }, policy.Decide(world, Activate(fromFocused: true)));
        Assert.Equal(new Reply { Allow = false }, policy.Decide(world, Activate(fromFocused: false)));
    }

    /// <summary>
    /// The bindings of FloatingPolicy::bindings(), with the same callbacks, in the same order; then
    /// the workspaces' (m2-plan appendix A).
    /// </summary>
    [Fact]
    public void ItDeclaresFloatingPolicysBindingsAndTheWorkspacesWhenTheSessionStarts()
    {
        static BindingDecl Focused(string spec, WindowAction action) => new() { Spec = spec, Action = new BindingAction { Focused = action } };
        static BindingDecl Called(string spec, uint id) =>
            new() { Spec = spec, Action = new BindingAction { Callback = new CallbackId { Value = id } } };
        static BindingDecl Repeating(string spec, uint id)
        {
            var decl = Called(spec, id);
            decl.Flags = new BindingFlags { Repeat = true };
            return decl;
        }
        var close = new WindowAction { Close = new Empty() };
        Assert.Equal([
            new Command
            {
                SetBindings = new SetBindings
                {
                    Bindings =
                    {
                        Repeating("Alt+Tab", 1),
                        Repeating("Alt+Shift+Tab", 2),
                        Focused("Mod+Q", close),
                        Focused("Alt+F4", close),
                        Focused("Mod+Up", new WindowAction { SetState = WindowState.Maximized }),
                        Focused("Mod+Down", new WindowAction { SetState = WindowState.Normal }),
                        Called("Alt+Mod+F", 3),
                        Called("Ctrl+Mod+Left", 4),
                        Called("Ctrl+Mod+Right", 5),
                        Called("Ctrl+Mod+Up", 6),
                        Called("Ctrl+Mod+Down", 7),
                        Called("Ctrl+Shift+Mod+Left", 8),
                        Called("Ctrl+Shift+Mod+Right", 9),
                        Called("Ctrl+Shift+Mod+Up", 10),
                        Called("Ctrl+Shift+Mod+Down", 11),
                    },
                },
            },
        ], DefaultPolicy.Create(new Sdk.PolicyContext()).Opening());
    }

    [Fact]
    public void AltModFMakesTheFocusedWindowFullscreenAndBack()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = DeskWith(1, 2);
        uint toggle = Callback(policy, "Alt+Mod+F");
        Assert.Equal([State(1, WindowState.Fullscreen)], Press(policy, world, toggle));
        Assert.Equal([State(1, WindowState.Normal)], Press(policy, world, toggle));
        world.WindowFocus = null;
        Assert.Empty(Press(policy, world, toggle));
    }

    /// <summary>
    /// The declarations kokeWM refused are reported, each on a line of the log with its keys
    /// and why; the policy changes nothing for them.
    /// </summary>
    [Fact]
    public void TheDeclarationsKokeWmRefusedAreReported()
    {
        var log = new StringWriter();
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext { Log = log });
        var world = DeskWith(1);
        Apply(world, policy.Notify(world, new Event { FocusChanged = new FocusChanged { Id = Id(1) } }));
        var refused = new BindingsRefused
        {
            Bindings =
            {
                new RefusedBinding { Spec = "Mod+Q", Reason = BindingRefusal.Configured, Detail = "the keys are bound already" },
                new RefusedBinding { Spec = "Alt+F4", Reason = BindingRefusal.Emergency, Detail = "an emergency combination" },
            },
        };
        Assert.Empty(policy.Notify(world, new Event { BindingsRefused = refused }));
        Assert.Equal(
            ["kokeWM refused the binding Mod+Q (Configured): the keys are bound already",
             "kokeWM refused the binding Alt+F4 (Emergency): an emergency combination"],
            log.ToString().Split(Environment.NewLine, StringSplitOptions.RemoveEmptyEntries).Where(l => l.StartsWith("kokeWM refused")));
        Assert.Empty(policy.Notify(world, new Event { BindingsRefused = new BindingsRefused() }));
        Assert.Equal(2, log.ToString().Split(Environment.NewLine, StringSplitOptions.RemoveEmptyEntries).Length);
    }

    [Fact]
    public void AltTabVisitsTheWindowsFrontToBackAndAltKeepsTheLast()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = DeskWith(1, 2, 3);

        Assert.Equal([Raise(2), Focus(2)], Press(policy, world, Forward(policy)));
        Press(policy, world, Forward(policy));
        Assert.Equal(Id(3), world.WindowFocus);
        Press(policy, world, Forward(policy));
        Assert.Equal(Id(1), world.WindowFocus);
        Press(policy, world, Backward(policy));
        Assert.Equal(Id(3), world.WindowFocus);
        ReleaseAlt(policy, world);

        Assert.Equal([Id(3), Id(1), Id(2)], world.Stack);
        Press(policy, world, Forward(policy));
        Assert.Equal(Id(1), world.WindowFocus);
    }

    [Fact]
    public void AWindowThatGoesLeavesTheCycle()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = DeskWith(1, 2, 3);
        Press(policy, world, Forward(policy));

        world.Windows.Remove(In(world, 3));
        world.Stack.Remove(Id(3));
        Assert.Empty(Untagged(policy.Notify(world, new Event { WindowUnmapped = Id(3) })));
        Press(policy, world, Forward(policy));
        Assert.Equal(Id(1), world.WindowFocus);
    }

    /// <summary>A single minimized window the cycle came back to stays shown and focused (FloatingPolicy minimizes it again).</summary>
    [Fact]
    public void AltTabOnASingleMinimizedWindowKeepsItShownAndFocused()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = DeskWith(1);
        In(world, 1).Minimized = true;
        world.WindowFocus = null;
        Assert.Equal([Minimized(1, false), Focus(1)], Press(policy, world, Forward(policy)));
        Assert.Equal([Minimized(1, true), Minimized(1, false), Focus(1)], Press(policy, world, Forward(policy)));
        Assert.False(In(world, 1).Minimized);
        Assert.Equal(Id(1), world.WindowFocus);
    }

    [Fact]
    public void AltTabWithoutWindowsOrOnTheOnlyFocusedOneSendsNothing()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        Assert.Empty(Press(policy, Desk(), Forward(policy)));
        Assert.Empty(Press(policy, DeskWith(1), Forward(policy)));
        Assert.Empty(Press(policy, DeskWith(1), 77));
    }

    [Fact]
    public void WindowsGoBackWhenTheirMonitorComesBack()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = DeskWith(1, 2, 3);
        var back = R(2100, 100, 400, 300);
        In(world, 1).Home = new Home { Head = Head("DP-1"), Rect = back };
        In(world, 2).Home = new Home { Head = Head("DP-7"), Rect = back };
        In(world, 3).Home = new Home { Head = Head("DP-1"), Rect = In(world, 3).Rect };

        var changed = new Event { OutputsChanged = new OutputsChanged { Outputs = { world.Outputs } } };
        Assert.Equal([Place(1, back)], Untagged(policy.Notify(world, changed)));
    }

    /// <summary>
    /// Stage 2 (m7 dog2): a policy's workspaces and <see cref="Sdk.PolicyBuilder.ReturnWindowsHome"/>
    /// put a window kokeWM moved off a monitor, and taken along meanwhile, back home and into its
    /// workspace there whichever of the two its builder was given first.
    /// </summary>
    [Fact]
    public void WorkspacesBeforeOrAfterReturnWindowsHomeDoTheSame()
    {
        var context = new Sdk.PolicyContext { ProtocolVersion = 2, Log = TextWriter.Null };
        IPolicy Built(bool workspacesFirst)
        {
            var builder = new Sdk.PolicyBuilder(context);
            return (workspacesFirst
                ? builder.Workspaces(4, 3, "Ctrl+Mod", "Ctrl+Shift+Mod").ReturnWindowsHome()
                : builder.ReturnWindowsHome().Workspaces(4, 3, "Ctrl+Mod", "Ctrl+Shift+Mod")).Build();
        }
        var returned = GroupWorkspacesHotplugTests.AwayAndBack(() => Built(false));
        Assert.Contains(returned, c => c is Sdk.Command.Place);
        Assert.Contains(returned, c => c is Sdk.Command.SetGroup);
        Assert.Equal(returned, GroupWorkspacesHotplugTests.AwayAndBack(() => Built(true)));
    }

    /// <summary>A monitor with a serial is the same monitor on any connector; one without is told apart by its connector.</summary>
    [Fact]
    public void AMonitorWithASerialComesBackOnAnyConnector()
    {
        var policy = DefaultPolicy.Create(new Sdk.PolicyContext());
        var world = DeskWith(1);
        var back = R(2100, 100, 400, 300);
        var serial = Head("DP-9");
        serial.Serial = "S1";
        In(world, 1).Home = new Home { Head = serial, Rect = back };
        world.Outputs[1].Identity.Serial = "S1";

        var changed = new Event { OutputsChanged = new OutputsChanged { Outputs = { world.Outputs } } };
        Assert.Equal([Place(1, back)], Untagged(policy.Notify(world, changed)));
    }
}
