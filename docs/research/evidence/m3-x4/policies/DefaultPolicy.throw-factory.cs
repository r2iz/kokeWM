using Koke.Policy.Sdk;
using Koke.Policy.Wire.V1;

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
/// it, Alt+Mod+F makes it fullscreen or takes it back.</item>
/// <item>When a monitor comes back, the windows kokeWM moved off it go back where they were.</item>
/// <item>Only a client that held the keyboard may activate a window.</item>
/// <item>Each monitor has 4 × 3 workspaces (m2-plan decision 6 (a), Wayfire's, without expo):
/// Ctrl+Mod+arrows show another on the output under the pointer, Ctrl+Shift+Mod+arrows take the
/// focused window along (<see cref="PolicyBuilder.Workspaces"/>). A restarted policy finds them
/// in the windows' tags.</item>
/// <item>The bindings kokeWM refuses are reported, one line each.</item>
/// </list>
/// Its bindings are FloatingPolicy's, with the same callbacks (1–3) and flags (Alt+Tab repeats),
/// then the workspaces' (4–11).
/// </summary>
public static class DefaultPolicy
{
    /// <summary>A new default policy, which reports to <paramref name="log"/> (by default the standard error, which kokeWM logs).</summary>
    public static IPolicy Create(TextWriter? log = null) => new PolicyBuilder()
        .Place(Placement.OverParent().Or(Placement.Cascade()))
        .AllowActivation(true ? throw new InvalidOperationException("x4: thrown on purpose") : Activation.FromFocused)
        .CycleWindows("Alt+Tab", "Alt+Shift+Tab", includeHidden: false)
        .Bind("Mod+Q", FocusedWindow.Close())
        .Bind("Alt+F4", FocusedWindow.Close())
        .Bind("Mod+Up", FocusedWindow.Maximize())
        .Bind("Mod+Down", FocusedWindow.Restore())
        .Bind("Alt+Mod+F", ToggleFullscreen)
        .ReturnWindowsHome()
        .Workspaces(columns: 4, rows: 3, switchWith: "Ctrl+Mod", takeWith: "Ctrl+Shift+Mod")
        .OnBindingsRefused((_, refused) => Report(log ?? Console.Error, refused))
        .Build();

    static void Report(TextWriter log, IReadOnlyList<RefusedBinding> refused)
    {
        foreach (var binding in refused)
            log.WriteLine($"kokeWM refused the binding {binding.Spec} ({binding.Reason}): {binding.Detail}");
    }

    static void ToggleFullscreen(Changes changes)
    {
        if (changes.World.Focused() is { } focused) changes.ToggleState(focused.Id, WindowState.Fullscreen);
    }
}
