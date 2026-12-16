// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Defaults;

/// <summary>
/// Wayfire's zoom, the default package's (stands for <see cref="Effect.Zoom"/>): a window grows from
/// a part of its size (the rule's, else a third) as it fades in, and shrinks so as it fades out.
/// By the trigger's duration and curve, else 400 ms of Wayfire's circle.
/// </summary>
public sealed class ZoomEffect : WindowEffect
{
    /// <summary>The default package's zoom, of a window shown or hidden (a close from its last picture).</summary>
    public ZoomEffect()
        : base(EffectKinds.Open | EffectKinds.Close | EffectKinds.Minimize | EffectKinds.Restore)
    {
        Input = EffectInput.Snapshot;
        DefaultPackage = true;
        StandsFor = Effect.Zoom;
    }

    /// <inheritdoc/>
    protected override EffectSpec Build(EffectContext e)
    {
        var look = BuiltInLook.Toward(e, scale: e.ZoomFrom, alpha: 0.0, squeeze: 0.0, zap: 0.0);
        return look.Spec(BuiltInLook.Timed(400, Curve.WayfireCircle), look.Drawn(e.Rest));
    }
}

/// <summary>
/// Wayfire's zap, the default package's (stands for <see cref="Effect.Zap"/>): like a screen
/// turned off, a window folds into a line, then a dot, as it fades out (and unfolds so as it
/// shows). By the trigger's duration and curve, else 250 ms linear.
/// </summary>
public sealed class ZapEffect : WindowEffect
{
    /// <summary>The default package's zap, of a window shown or hidden (a close from its last picture).</summary>
    public ZapEffect()
        : base(EffectKinds.Open | EffectKinds.Close | EffectKinds.Minimize | EffectKinds.Restore)
    {
        Input = EffectInput.Snapshot;
        DefaultPackage = true;
        StandsFor = Effect.Zap;
    }

    /// <inheritdoc/>
    protected override EffectSpec Build(EffectContext e)
    {
        var look = BuiltInLook.Toward(e, scale: 1.0, alpha: 0.0, squeeze: 0.0, zap: 1.0);
        return look.Spec(BuiltInLook.Timed(250, null), look.Drawn(e.Rest));
    }
}

/// <summary>
/// Wayfire's squeezimize, the default package's (stands for <see cref="Effect.Squeezimize"/>): a
/// window squeezes, opaque, into where it minimizes to (the rule's target, else the taskbar's or
/// the app's hint, else the bottom middle of its output: <see cref="EffectContext.Target"/>), and
/// out of it as it comes back or opens. By the trigger's duration and curve, else 500 ms of
/// Wayfire's sigmoid.
/// </summary>
public sealed class SqueezimizeEffect : WindowEffect
{
    /// <summary>The default package's squeezimize, of a window that opens, is minimized or comes back.</summary>
    public SqueezimizeEffect()
        : base(EffectKinds.Open | EffectKinds.Minimize | EffectKinds.Restore)
    {
        DefaultPackage = true;
        StandsFor = Effect.Squeezimize;
    }

    /// <inheritdoc/>
    protected override EffectSpec Build(EffectContext e)
    {
        var look = BuiltInLook.Toward(e, scale: 1.0, alpha: 1.0, squeeze: 1.0, zap: 0.0);
        return look.Spec(BuiltInLook.Timed(500, Curve.WayfireSigmoid), look.Drawn(e.Rest));
    }
}

/// <summary>
/// A fade, the default package's (stands for <see cref="Effect.Fade"/>): a window fades in as it
/// shows and out as it hides, a group switch's windows too. By the trigger's duration and curve,
/// else 300 ms of Wayfire's circle.
/// </summary>
public sealed class FadeEffect : WindowEffect
{
    /// <summary>The default package's fade, of a window shown or hidden (a close from its last picture), or by a group switch.</summary>
    public FadeEffect()
        : base(EffectKinds.Open | EffectKinds.Close | EffectKinds.Minimize | EffectKinds.Restore | EffectKinds.GroupSwitch)
    {
        Input = EffectInput.Snapshot;
        DefaultPackage = true;
        StandsFor = Effect.Fade;
    }

    /// <inheritdoc/>
    protected override EffectSpec Build(EffectContext e)
    {
        var look = BuiltInLook.Toward(e, scale: 1.0, alpha: 0.0, squeeze: 0.0, zap: 0.0);
        return look.Spec(BuiltInLook.Timed(300, Curve.WayfireCircle), look.Drawn(e.Rest));
    }
}
