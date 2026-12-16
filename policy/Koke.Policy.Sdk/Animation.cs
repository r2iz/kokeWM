// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Sdk;

/// <summary>A built-in effect of kokeWM's (stage 2 of the contract).</summary>
public enum Effect
{
    /// <summary>Not specified: kokeWM's rules, then its configuration, decide.</summary>
    Unspecified = 0,
    /// <summary>No animation: at once.</summary>
    None = 1,
    /// <summary>The window fades.</summary>
    Fade = 2,
    /// <summary>Wayfire's zoom.</summary>
    Zoom = 3,
    /// <summary>Wayfire's zap.</summary>
    Zap = 4,
    /// <summary>Wayfire's squeezimize.</summary>
    Squeezimize = 5,
    /// <summary>A group switch that slides.</summary>
    Slide = 6,
    /// <summary>The old and the new contents cross-fade.</summary>
    Crossfade = 7,
}

/// <summary>How the progress of an animation goes with its time; none (null) is linear.</summary>
public abstract record Curve
{
    private protected Curve()
    {
    }

    /// <summary>A damped spring from 0 to 1 (each value above 0).</summary>
    public sealed record Spring(double Stiffness, double Damping, double Mass) : Curve;

    /// <summary>From (0, 0) to (1, 1) through (<paramref name="X1"/>, <paramref name="Y1"/>) and (<paramref name="X2"/>, <paramref name="Y2"/>), as CSS's cubic-bezier.</summary>
    public sealed record Bezier(double X1, double Y1, double X2, double Y2) : Curve;

    /// <summary>The progress at evenly spaced times from start to end: 2 to 64 values.</summary>
    public sealed record Lut(IReadOnlyList<float> Values) : Curve
    {
        /// <summary>Whether <paramref name="other"/> holds the same values.</summary>
        public bool Equals(Lut? other) => other is not null && Values.SequenceEqual(other.Values);

        /// <inheritdoc/>
        public override int GetHashCode() => Values.Count;
    }

    /// <summary>Wayfire's <c>circle</c> (<c>sqrt(2x − x²)</c>), as kokeWM's effects fit it.</summary>
    public static Curve WayfireCircle { get; } = new Bezier(0.0, 0.544, 0.44, 1.0);

    /// <summary>Wayfire's <c>sigmoid</c> (<c>(1 + e⁻⁶) / (1 + e^(6 − 12x))</c>) in 64 values.</summary>
    public static Curve WayfireSigmoid { get; } = new Lut([.. Enumerable.Range(0, 64).Select(i =>
        (float)((1 + Math.Exp(-6)) / (1 + Math.Exp(6 - 12 * (i / 63.0)))))]);
}

/// <summary>
/// How kokeWM animates a change on its own, every frame (stage 2 of the contract). Made by its
/// factories: <see cref="Unspecified"/> leaves it to kokeWM's rules and configuration,
/// <see cref="None"/> is at once, and each effect takes only its own parameters.
/// </summary>
public sealed record Transition
{
    Transition(Effect effect, TimeSpan duration, Curve? curve)
    {
        Effect = effect;
        Duration = duration;
        Curve = curve;
    }

    /// <summary>The effect.</summary>
    public Effect Effect { get; }

    /// <summary>How long it takes (kokeWM clamps it to its cap; for a spring, the longest it may take).</summary>
    public TimeSpan Duration { get; }

    /// <summary>The curve; null: linear.</summary>
    public Curve? Curve { get; }

    /// <summary>A zoom's starting part of the window's size (above 0, at most 1); null: kokeWM's configuration's.</summary>
    public double? ZoomFrom { get; private init; }

    /// <summary>A slide's gap between the groups in logical pixels; null: kokeWM's configuration's.</summary>
    public uint? SlideGap { get; private init; }

    /// <summary>Where a squeezimize squeezes the window into; null: the bottom middle of its output.</summary>
    public Rect? SqueezeInto { get; private init; }

    /// <summary>
    /// An effect the policy declared (stage 4; <see cref="PolicyBuilder.Effects"/>) that kokeWM
    /// runs instead of <see cref="Effect"/>, with this duration, curve and parameters as its start
    /// (<c>Transition.Zoom(…) with { UserEffect = new EffectId(1) }</c>); <see cref="Effect"/> is what
    /// a session of a lower stage, or one whose effect is forgotten or refused, takes. Null: none.
    /// </summary>
    public EffectId? UserEffect { get; init; }

    /// <summary>Not specified: kokeWM's rules, then its configuration, decide.</summary>
    public static Transition Unspecified { get; } = new(Effect.Unspecified, TimeSpan.Zero, null);

    /// <summary>At once, with no animation.</summary>
    public static Transition None { get; } = new(Effect.None, TimeSpan.Zero, null);

    /// <summary>A fade.</summary>
    public static Transition Fade(TimeSpan duration, Curve? curve = null) => new(Effect.Fade, duration, curve);

    /// <summary>Wayfire's zoom, from <paramref name="from"/> of the window's size (null: kokeWM's configuration's).</summary>
    public static Transition Zoom(TimeSpan duration, Curve? curve = null, double? from = null) =>
        new(Effect.Zoom, duration, curve) { ZoomFrom = from };

    /// <summary>Wayfire's zap.</summary>
    public static Transition Zap(TimeSpan duration, Curve? curve = null) => new(Effect.Zap, duration, curve);

    /// <summary>Wayfire's squeezimize, into <paramref name="into"/> (null: the bottom middle of the window's output).</summary>
    public static Transition Squeezimize(TimeSpan duration, Curve? curve = null, Rect? into = null) =>
        new(Effect.Squeezimize, duration, curve) { SqueezeInto = into };

    /// <summary>A slide between groups, <paramref name="gap"/> logical pixels apart (null: kokeWM's configuration's).</summary>
    public static Transition Slide(TimeSpan duration, Curve? curve = null, uint? gap = null) =>
        new(Effect.Slide, duration, curve) { SlideGap = gap };

    /// <summary>The old and the new contents cross-fade.</summary>
    public static Transition Crossfade(TimeSpan duration, Curve? curve = null) => new(Effect.Crossfade, duration, curve);
}

/// <summary>What kokeWM animates on its own, without asking the policy.</summary>
public enum AnimationTrigger
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary>A window's surface went: kokeWM animates its last picture.</summary>
    Close = 1,
    /// <summary>A client asked to minimize its window.</summary>
    Minimize = 2,
    /// <summary>A client asked to maximize or fullscreen its window, or to leave either (a taskbar's request for it too, and the maximize button of kokeWM's decoration).</summary>
    State = 3,
    /// <summary>A window's first commit after it maps (stage 4).</summary>
    Open = 4,
    /// <summary>An output switches its group (stage 4).</summary>
    GroupSwitch = 5,
    /// <summary>A window comes back from minimized (stage 4).</summary>
    Restore = 6,
}

/// <summary>A window's role, for <see cref="WindowMatch"/>.</summary>
public enum WindowRole
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary>A window without a parent.</summary>
    Normal = 1,
    /// <summary>A window with a parent (a dialog).</summary>
    Dialog = 2,
}

/// <summary>Which windows a rule is for: those that match every part given.</summary>
public sealed record WindowMatch
{
    /// <summary>Empty: any app id.</summary>
    public string AppId { get; init; } = "";

    /// <summary>Empty: any role (the match keeps its own copy).</summary>
    /// <exception cref="ArgumentException">
    /// A role other than <see cref="WindowRole.Normal"/> and <see cref="WindowRole.Dialog"/>:
    /// kokeWM cannot read it, and would skip the whole message the match is in (J-4753).
    /// </exception>
    public IReadOnlyList<WindowRole> Roles
    {
        get;
        init
        {
            ArgumentNullException.ThrowIfNull(value);
            foreach (var role in value)
            {
                if (role is not (WindowRole.Normal or WindowRole.Dialog))
                    throw new ArgumentException($"a window match has the roles Normal and Dialog, not {role}", nameof(value));
            }
            field = [.. value];
        }
    } = [];

    /// <summary>Whether <paramref name="other"/> matches the same windows.</summary>
    public bool Equals(WindowMatch? other) => other is not null && AppId == other.AppId && Roles.SequenceEqual(other.Roles);

    /// <inheritdoc/>
    public override int GetHashCode() => HashCode.Combine(AppId, Roles.Count);
}

/// <summary>A rule of how kokeWM animates what it does on its own (<see cref="Command.SetAnimationRules"/>).</summary>
public sealed record AnimationRule(AnimationTrigger Trigger, Transition Transition)
{
    /// <summary>The windows it is for; null: every window.</summary>
    public WindowMatch? Match { get; init; }
}
