// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// kokeWM's default policy. kokeWM copies this directory into ~/.config/kokewm/policy/ once,
// and builds the *.cs files there whenever they change: that copy is yours to edit freely.
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;

namespace Koke.Policy.Default;

/// <summary>
/// kokeWM's default policy, which does what kokeWM's built-in FloatingPolicy does, so that
/// handing over between them moves nothing (m2-plan 3.12, appendix A), and has workspaces:
/// <list type="bullet">
/// <item>A new window goes on the output under the pointer (else the focused window's, else the
/// first), at the first free step of a cascade from the top left of its usable part; a dialog
/// goes over the middle of its parent. New windows take the focus and decorate themselves.</item>
/// <item>Alt+Tab and Alt+Shift+Tab cycle through the windows of the workspaces shown, minimized
/// ones too; Mod+Q and Alt+F4 close the focused window, Mod+Up maximizes it, Mod+Down restores
/// it (stage 1; the grid below from stage 2), Alt+Mod+F makes it fullscreen or takes it back.</item>
/// <item>From the contract's stage 2, Mod+Up maximizes the focused window and Mod+Down gives it
/// back its place, Mod+Left and Mod+Right put it in a half of its output, and Mod with the keypad's
/// digits in the slot the digit lays out (Wayfire's grid; 5 maximizes, 0 gives the place back),
/// cross-fading over 300 ms (<see cref="PolicyBuilder.Grid"/>).</item>
/// <item>When a monitor comes back, the windows kokeWM moved off it go back where they were.</item>
/// <item>Only a client that held the keyboard may activate a window.</item>
/// <item>Each monitor has 4 × 3 workspaces (m2-plan decision 6 (a), Wayfire's, without expo):
/// Ctrl+Mod+arrows show another on the output under the pointer, Ctrl+Shift+Mod+arrows take the
/// focused window along (<see cref="PolicyBuilder.Workspaces"/>). A restarted policy finds them
/// in the windows' tags.</item>
/// <item>The bindings kokeWM refuses are reported, one line each, to the context's log.</item>
/// <item>From the contract's stage 2 (kokeWM M4 on), the workspaces are kokeWM's groups, which it
/// slides between; a move dropped at the top of an output maximizes the window, at its left or
/// right edge takes half of the output, at a corner a quarter (Wayfire's move snapping). Windows
/// open, close and are minimized as kokeWM's configuration says (Wayfire's zoom, zap and
/// squeezimize by default): this policy declares no animation, so that the configuration's
/// <c>[animations]</c> stay the user's to change (<see cref="PolicyBuilder.Animate"/> declares
/// them in a policy). A kokeWM of stage 1 gets none of these, and the policy says so once.</item>
/// <item>From the contract's stage 3 (kokeWM M6 on), the server-side-decorated windows have kokeWM's
/// default decoration, the default package's (<see cref="DefaultDecoration"/>: Wayfire's look),
/// which kokeWM also keeps for when no policy runs. To decorate some windows otherwise, give your
/// decorations before it: <c>.Decorate(new Mine(), new DefaultDecoration())</c>.</item>
/// <item>From the contract's stage 4 (kokeWM M7 on), windows open, close, are minimized and
/// switch groups with the default package's effects (<see cref="DefaultEffects"/>: Wayfire's zoom,
/// zap, squeezimize, fade, slide and the grid's crossfade), which run the built-in that the
/// configuration's <c>[animations]</c> or a rule names, and which kokeWM keeps for when no policy
/// runs. The SDK declares them for any policy that does not say
/// <see cref="PolicyBuilder.WithoutDefaultPackage"/>; this one names them, first, so that a rule
/// of yours can name one by its id (1 to 6, in that order) with <c>Transition.UserEffect</c>. To
/// add effects of your own, give them after: <c>.Effects([.. DefaultEffects.All(), new Mine()])</c>.</item>
/// </list>
/// Its bindings are FloatingPolicy's, with the same callbacks (1–3) and flags (Alt+Tab repeats),
/// then the workspaces' (4–11), then from stage 2 the grid's (12–25) in place of FloatingPolicy's
/// Mod+Up and Mod+Down.
/// </summary>
public static class DefaultPolicy
{
    /// <summary>A new default policy, which reports to <paramref name="context"/>'s log (by default the standard error, which kokeWM logs).</summary>
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        var policy = new PolicyBuilder(context)
            .Place(Placement.OverParent().Or(Placement.Cascade()))
            .AllowActivation(Activation.FromFocused)
            // Or let a notification or a panel the user just clicked hand the focus on too (stage 5): .AllowActivation(Activation.FromFocusedOrClicked)
            .CycleWindows("Alt+Tab", "Alt+Shift+Tab", includeHidden: false)
            .Bind("Mod+Q", FocusedWindow.Close())
            .Bind("Alt+F4", FocusedWindow.Close());
        // Stage 1 has no transitions: kokeWM maximizes and restores by itself, as FloatingPolicy.
        if (context.ProtocolVersion < 2)
            policy.Bind("Mod+Up", FocusedWindow.Maximize()).Bind("Mod+Down", FocusedWindow.Restore());
        policy
            .Bind("Alt+Mod+F", ToggleFullscreen)
            .ReturnWindowsHome()
            .Workspaces(columns: 4, rows: 3, switchWith: "Ctrl+Mod", takeWith: "Ctrl+Shift+Mod")
            .OnBindingsRefused((_, refused) => Report(context.Log, refused))
            .OnDeclarationsRefused((_, refused) => Report(context.Log, refused));
        // Focus follows the mouse as Sway's focus_follows_mouse yes (stage 5): policy.FocusFollowsMouse(FocusFollowsMouseMode.Yes);
        // Stage 1 has no snap zones (its kokeWM snaps at the top edge alone), nor the grid's
        // crossfade.
        if (context.ProtocolVersion >= 2)
            policy.SnapZones(SnapZone.Wayfire())
                .Grid("Mod", Transition.Crossfade(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle));
        // Stage 2 has no decorations of a policy's (kokeWM draws its own).
        if (context.ProtocolVersion >= 3)
            policy.Decorate(new DefaultDecoration());
        // Stage 3 has no effects of a policy's (kokeWM draws its built-in ones).
        if (context.ProtocolVersion >= 4)
            policy.Effects(DefaultEffects.All());
        return policy.Build();
    }

    static void Report(TextWriter log, IReadOnlyList<RefusedBinding> refused)
    {
        foreach (var binding in refused)
            log.WriteLine($"kokeWM refused the binding {binding.Spec} ({binding.Reason}): {binding.Detail}");
    }

    static void Report(TextWriter log, IReadOnlyList<RefusedDeclaration> refused)
    {
        foreach (var part in refused)
            log.WriteLine($"kokeWM refused item {part.Index} of the {part.Kind} declaration: {part.Detail}");
    }

    static void ToggleFullscreen(Changes changes)
    {
        if (changes.World.Focused() is { } focused) changes.ToggleState(focused.Id, WindowState.Fullscreen);
    }
}
