// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// A window effect of the policy's (stage 4; ADR-032 decision 4): kokeWM runs it on its own when
/// one of its <see cref="Kinds"/> happens to a window, with no round trip to the policy. Its
/// <see cref="Build"/> says what it drives and how the window looks every frame, of symbolic
/// values (<see cref="EffectContext"/>): the SDK runs it when it declares the effect, once for
/// each combination of the facts it reads (<see cref="EffectContext.HasTarget"/>, …), and sends
/// what it recorded; kokeWM evaluates that when the effect runs.
/// </summary>
/// <example>
/// <code>
/// sealed class Fade : WindowEffect
/// {
///     public Fade() : base(EffectKinds.Open | EffectKinds.Close) { }
///
///     protected override EffectSpec Build(EffectContext e)
///     {
///         var alpha = new EffectValue(EffectProp.Opacity, Sym.Select(e.Showing, 0.0, 1.0), Sym.Select(e.Showing, 1.0, 0.0));
///         return new EffectSpec
///         {
///             Values = { alpha },
///             Animation = EffectMotion.FromTrigger(Animation.Timed(300)),
///             Opacity = Sym.Clamp(alpha.Current, 0.0, 1.0),
///         };
///     }
/// }
/// </code>
/// </example>
public abstract class WindowEffect
{
    /// <summary>An effect that runs on <paramref name="kinds"/>.</summary>
    /// <exception cref="ArgumentException">No kind, or one that is none of <see cref="EffectKinds"/>.</exception>
    protected WindowEffect(EffectKinds kinds)
    {
        if (kinds == 0 || (kinds & ~EffectKinds.All) != 0)
            throw new ArgumentException($"an effect runs on some of {nameof(EffectKinds)}, not {kinds}", nameof(kinds));
        Kinds = kinds;
    }

    /// <summary>What it runs on.</summary>
    public EffectKinds Kinds { get; }

    /// <summary>What it draws from: the live window by default.</summary>
    public EffectInput Input { get; init; } = EffectInput.Window;

    /// <summary>
    /// How far its drawn rectangle may go past the rectangles kokeWM holds for it (the rest one,
    /// the launch origin, the minimize target, the old one), logical pixels 0 to 512: kokeWM
    /// keeps it within that and damages that much. 0 by default.
    /// </summary>
    public double Reach { get; init; }

    /// <summary>
    /// The effect kokeWM runs instead when it cannot run this one as a change starts: over its CPU
    /// budget, past the user effects that run at once, or its <see cref="Shader"/> cannot draw then
    /// (not checked yet, its pipeline not built, refused, quarantined or sent back by the GPU watch);
    /// one of the effects declared with it; null: none (the change is at once). kokeWM chooses once,
    /// at the start: a shader that stops drawing while the effect runs (a frame over the shared
    /// budget, a quarantine, the watch) leaves this effect running, drawn without the shader.
    /// </summary>
    public WindowEffect? Fallback { get; init; }

    /// <summary>
    /// The shader it draws the window with (stage 4); null: kokeWM's own drawing of the look its
    /// Build gives. The SDK declares the shader with the effect. A change that starts before
    /// kokeWM has checked the shader and built its pipeline, or after it refused it
    /// (<see cref="Event.ShaderRejected"/>), runs the <see cref="Fallback"/> (none: at once).
    /// </summary>
    public EffectShader? Shader { get; init; }

    /// <summary>Whether it is the default package's (m7-plan 4.8).</summary>
    internal bool DefaultPackage { get; init; }

    /// <summary>The built-in effect of stage 2 it stands for (the default package's only).</summary>
    internal Effect? StandsFor { get; init; }

    /// <summary>
    /// What the effect drives and how the window looks, of <paramref name="e"/>'s symbolic values:
    /// it is run once for each combination of the facts it reads, and must give the same each
    /// time it runs on the same facts (the SDK runs it twice to see).
    /// </summary>
    protected abstract EffectSpec Build(EffectContext e);

    /// <summary>Its Build, for the recorder.</summary>
    internal EffectSpec BuildIn(EffectContext e) => Build(e);
}

/// <summary>What an effect runs on (ADR-032 decision 4's kinds).</summary>
[Flags]
public enum EffectKinds
{
    /// <summary>A window opens.</summary>
    Open = 1,
    /// <summary>A window closes: the effect draws its last picture.</summary>
    Close = 2,
    /// <summary>A window is minimized.</summary>
    Minimize = 4,
    /// <summary>A window comes back from minimized.</summary>
    Restore = 8,
    /// <summary>A window is maximized, made fullscreen or tiled, or leaves it (with the old content's crossfade).</summary>
    State = 16,
    /// <summary>An output switches its group.</summary>
    GroupSwitch = 32,
    /// <summary>While a window is moved or resized (a continuing effect, which <see cref="EffectValue.Binding"/>s drive).</summary>
    Move = 64,
    /// <summary>All of them.</summary>
    All = Open | Close | Minimize | Restore | State | GroupSwitch | Move,
}

/// <summary>What an effect draws from (ADR-032 decision 4's inputs).</summary>
public enum EffectInput
{
    /// <summary>The live window (and its decoration, as one layer while a mesh bends it).</summary>
    Window = 1,
    /// <summary>Its last picture (a close).</summary>
    Snapshot = 2,
    /// <summary>The old content and the new (a state change).</summary>
    OldAndNew = 3,
}

/// <summary>Why the SDK cannot declare an effect: what its Build did that cannot be recorded, or a cap of the contract it is past.</summary>
public sealed class EffectException(string message, Exception? inner = null) : Exception(message, inner);
