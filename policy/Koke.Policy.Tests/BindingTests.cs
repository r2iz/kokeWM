// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Wire.V1;
using static Koke.Policy.Tests.Worlds;
using Activation = Koke.Policy.Sdk.Activation;
using FocusedWindow = Koke.Policy.Sdk.FocusedWindow;
using PolicyBuilder = Koke.Policy.Sdk.PolicyBuilder;
using Sdk = Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>The key bindings of a <see cref="PolicyBuilder"/>: declared once, answered by callback.</summary>
public class BindingTests
{
    static BindingDecl Decl(string spec, WindowAction focused) =>
        new() { Spec = spec, Action = new BindingAction { Focused = focused } };

    static BindingDecl Decl(string spec, uint callback) =>
        new() { Spec = spec, Action = new BindingAction { Callback = new CallbackId { Value = callback } } };

    static Command SetBindings(params BindingDecl[] decls) => new() { SetBindings = new SetBindings { Bindings = { decls } } };

    [Fact]
    public void TheDeclarationsAreSentAsOneSetBindingsWhenTheSessionStarts()
    {
        var policy = new PolicyBuilder()
            .Bind("Mod+Q", FocusedWindow.Close())
            .Bind("Alt+Tab", _ => { })
            .Bind("Mod+Up", FocusedWindow.SetState(Sdk.WindowState.Maximized))
            .Bind("Mod+Down", FocusedWindow.Restore())
            .Bind("Alt+Shift+Tab", _ => { })
            .Bind("Mod+Shift+M", FocusedWindow.Minimize())
            .Bind("Mod+Shift+F", FocusedWindow.Fullscreen())
            .Bind("Mod+Shift+Up", FocusedWindow.Raise())
            .Bind("Mod+Shift+Down", FocusedWindow.Lower())
            .Bind("Mod+M", FocusedWindow.Maximize())
            .Build();
        Assert.Equal([
            SetBindings(
                Decl("Mod+Q", new WindowAction { Close = new Empty() }),
                Decl("Alt+Tab", 1),
                Decl("Mod+Up", new WindowAction { SetState = WindowState.Maximized }),
                Decl("Mod+Down", new WindowAction { SetState = WindowState.Normal }),
                Decl("Alt+Shift+Tab", 2),
                Decl("Mod+Shift+M", new WindowAction { SetMinimized = true }),
                Decl("Mod+Shift+F", new WindowAction { SetState = WindowState.Fullscreen }),
                Decl("Mod+Shift+Up", new WindowAction { Raise = new Empty() }),
                Decl("Mod+Shift+Down", new WindowAction { Lower = new Empty() }),
                Decl("Mod+M", new WindowAction { SetState = WindowState.Maximized })),
        ], policy.Opening());
    }

    /// <summary>
    /// A binding's flags go with its declaration: kokeWM repeats it while its keys are held, or
    /// runs it while the screen is locked or a client inhibits the shortcuts. Without flags,
    /// none (no flags on the wire).
    /// </summary>
    [Fact]
    public void FlagsGoWithTheirDeclarations()
    {
        var policy = new PolicyBuilder()
            .Bind("XF86AudioRaiseVolume", c => c.Spawn("pamixer", "-i", "5"), new Sdk.BindingFlags { Repeat = true, WhenLocked = true })
            .Bind("Mod+Q", FocusedWindow.Close(), new Sdk.BindingFlags { WhenInhibited = true })
            .Bind("Mod+W", FocusedWindow.Close())
            .Build();
        var flags = policy.Opening().Single().SetBindings.Bindings.Select(b => b.Flags).ToList();
        Assert.Equal(new BindingFlags { Repeat = true, WhenLocked = true }, flags[0]);
        Assert.Equal(new BindingFlags { WhenInhibited = true }, flags[1]);
        Assert.Null(flags[2]);
    }

    /// <summary>The window cycle goes on while its keys are held (FloatingPolicy's does).</summary>
    [Fact]
    public void TheWindowCycleRepeats()
    {
        var bindings = new PolicyBuilder().CycleWindows("Alt+Tab", "Alt+Shift+Tab").Build()
            .Opening().Single().SetBindings.Bindings;
        Assert.All(bindings, b => Assert.Equal(new BindingFlags { Repeat = true }, b.Flags));
    }

    /// <summary>The declarations kokeWM refused reach the policy's handler, with why.</summary>
    [Fact]
    public void TheDeclarationsKokeWmRefusedReachTheHandler()
    {
        var seen = new List<string>();
        var policy = new PolicyBuilder()
            .Bind("Mod+Q", FocusedWindow.Close())
            .OnBindingsRefused((_, refused) => seen.AddRange(refused.Select(r => $"{r.Spec} {r.Reason}")))
            .Build();
        var refused = new BindingsRefused
        {
            Bindings = { new RefusedBinding { Spec = "Mod+Q", Reason = BindingRefusal.Configured, Detail = "bound" } },
        };
        Assert.Empty(policy.Notify(DeskWith(1), new Event { BindingsRefused = refused }));
        Assert.Equal(["Mod+Q Configured"], seen);
    }

    [Fact]
    public void APolicyThatBindsNothingLeavesKokeWmsBindings()
    {
        Assert.Empty(new PolicyBuilder().Build().Opening());
    }

    [Fact]
    public void KeysAreDeclaredOnceAndNeverEmpty()
    {
        var builder = new PolicyBuilder().Bind(" Mod+Q ", FocusedWindow.Close());
        Assert.Throws<ArgumentException>(() => builder.Bind("Mod+Q", _ => { }));
        Assert.Throws<ArgumentException>(() => builder.Bind("  ", FocusedWindow.Close()));
        Assert.Throws<ArgumentNullException>(() => builder.Bind("Mod+W", (Sdk.WindowAction)null!));
        Assert.Equal([SetBindings(Decl("Mod+Q", new WindowAction { Close = new Empty() }))], builder.Build().Opening());
    }

    [Fact]
    public void ACallbackAnswersItsBindingWithTheCommandsThatChangeTheWorld()
    {
        var world = DeskWith(1, 2);
        var policy = new PolicyBuilder()
            .Bind("Mod+1", c => c.Raise(SdkId(1)).Focus(SdkId(1)))
            .Bind("Mod+2", c => c.Raise(SdkId(2)).Focus(SdkId(2)))
            .Build();
        Assert.Equal(new Reply { Commands = new Commands() }, policy.Decide(world, Binding(1)));
        Assert.Equal(new Reply { Commands = new Commands { Commands_ = { Raise(2), Focus(2) } } }, policy.Decide(world, Binding(2)));
    }

    [Fact]
    public void AnUnknownCallbackIsAnsweredWithNothing()
    {
        var policy = new PolicyBuilder().Bind("Mod+1", c => c.Spawn("foot")).Build();
        Assert.Equal(new Reply { Commands = new Commands() }, policy.Decide(DeskWith(1), Binding(0)));
        Assert.Equal(new Reply { Commands = new Commands() }, policy.Decide(DeskWith(1), Binding(2)));
    }

    [Fact]
    public void AnEventHandlerAnswersWithTheCommandsThatChangeTheWorld()
    {
        var world = DeskWith(1, 2);
        var seen = new List<string>();
        var policy = new PolicyBuilder()
            .OnWindowMapped((c, w) => { seen.Add($"mapped {w.Id.Index}"); c.Raise(w.Id).Focus(w.Id); })
            .OnWindowMapped((c, w) => seen.Add("again"))
            .OnFocusChanged((c, id) => seen.Add($"focus {id?.Index}"))
            .OnModifiersReleased(_ => seen.Add("released"))
            .Build();
        Assert.Equal([Raise(2), Focus(2)], policy.Notify(world, new Event { WindowMapped = In(world, 2) }));
        Assert.Empty(policy.Notify(world, new Event { WindowMapped = In(world, 1) }));
        Assert.Empty(policy.Notify(world, new Event { FocusChanged = new FocusChanged() }));
        Assert.Empty(policy.Notify(world, new Event { ModifiersReleased = new Empty() }));
        Assert.Empty(policy.Notify(world, new Event { WindowUnmapped = Id(2) }));
        Assert.Equal(["mapped 2", "again", "mapped 1", "again", "focus ", "released"], seen);
    }

    [Fact]
    public void ActivationIsAllowedFromTheFocusedClientUnlessThePolicySaysOtherwise()
    {
        var world = DeskWith(1, 2);
        var byDefault = new PolicyBuilder().Build();
        Assert.Equal(new Reply { Allow = true }, byDefault.Decide(world, Activate(fromFocused: true)));
        Assert.Equal(new Reply { Allow = false }, byDefault.Decide(world, Activate(fromFocused: false)));
        var always = new PolicyBuilder().AllowActivation(Activation.Always).Build();
        Assert.Equal(new Reply { Allow = true }, always.Decide(world, Activate(fromFocused: false)));
    }
}
