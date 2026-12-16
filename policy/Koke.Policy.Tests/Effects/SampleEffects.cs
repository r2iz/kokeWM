// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// kokeWM's fx look (KC/fx/look.rs: <c>Look::visual</c>, <c>zap_scales</c>,
/// <c>scaled_about_middle</c>) as symbolic values, in its order of operations, so that the
/// effects below record what the built-in effects compute (P0-4). The default package's own
/// (E4) is to be written from it.
/// </summary>
static class WindowLooks
{
    /// <summary>The height a zap folds a window into, and the width of its dot (look.rs's ZAP_LINE).</summary>
    const double ZapLine = 2.0;

    /// <summary>Where a window resting at <paramref name="rest"/> is drawn at <paramref name="scale"/>, zapped <paramref name="zap"/> of the way.</summary>
    public static SymRect Drawn(SymRect rest, Sym scale, Sym zap)
    {
        scale = Sym.Max(scale, 0.0);
        var (zx, zy) = ZapScales(zap, rest);
        var (sx, sy) = (scale * zx, scale * zy);
        return SymRect.Select((sx == 1.0) & (sy == 1.0), rest, rest.ScaledAboutMiddle(sx, sy));
    }

    /// <summary>The look's alpha.</summary>
    public static Sym Alpha(Sym alpha) => Sym.Clamp(alpha, 0.0, 1.0);

    static (Sym, Sym) ZapScales(Sym zap, SymRect rest)
    {
        zap = Sym.Select(Sym.IsNaN(zap), 0.0, Sym.Clamp(zap, 0.0, 1.0));
        Sym Line(Sym extent) => Sym.Select(extent > ZapLine, ZapLine / extent, 1.0);
        var (dot, flat) = (Line(rest.Width), Line(rest.Height));
        var first = zap <= 0.5;
        return (Sym.Select(first, 1.0, 1.0 - (zap - 0.5) * 2.0 * (1.0 - dot)),
                Sym.Select(first, 1.0 - zap * 2.0 * (1.0 - flat), flat));
    }

    /// <summary>The trigger's duration and curve, else Wayfire's 300 ms circle.</summary>
    public static EffectMotion Triggered => EffectMotion.FromTrigger(new UiAnimation.Timed(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle));
}

/// <summary>Wayfire's zoom (an open): from ZOOM_FROM of the window's size and transparent.</summary>
sealed class Zoom : WindowEffect
{
    public Zoom()
        : base(EffectKinds.Open)
    {
    }

    protected override EffectSpec Build(EffectContext e)
    {
        var scale = new EffectValue(EffectProp.Scale, e.ZoomFrom, 1.0);
        var alpha = new EffectValue(EffectProp.Opacity, 0.0, 1.0);
        return new EffectSpec
        {
            Values = { scale, alpha },
            Animation = WindowLooks.Triggered,
            Drawn = WindowLooks.Drawn(e.Rest, scale.Current, 0.0),
            Opacity = WindowLooks.Alpha(alpha.Current),
        };
    }
}

/// <summary>A fade, in when the window shows and out when it hides.</summary>
sealed class Fade : WindowEffect
{
    public Fade()
        : base(EffectKinds.Open | EffectKinds.Close)
    {
    }

    protected override EffectSpec Build(EffectContext e)
    {
        var alpha = new EffectValue(EffectProp.Opacity, Sym.Select(e.Showing, 0.0, 1.0), Sym.Select(e.Showing, 1.0, 0.0));
        return new EffectSpec
        {
            Values = { alpha },
            Animation = WindowLooks.Triggered,
            Drawn = WindowLooks.Drawn(e.Rest, 1.0, 0.0),
            Opacity = WindowLooks.Alpha(alpha.Current),
        };
    }
}

/// <summary>Wayfire's zap (a close): the window folds into a line, then a dot, fading.</summary>
sealed class Zap : WindowEffect
{
    public Zap()
        : base(EffectKinds.Close)
    {
        Input = EffectInput.Snapshot;
    }

    protected override EffectSpec Build(EffectContext e)
    {
        var alpha = new EffectValue(EffectProp.Opacity, 1.0, 0.0);
        var zap = new EffectValue(EffectProp.Zap, 0.0, 1.0);
        return new EffectSpec
        {
            Values = { alpha, zap },
            Animation = WindowLooks.Triggered,
            Drawn = WindowLooks.Drawn(e.Rest, 1.0, zap.Current),
            Opacity = WindowLooks.Alpha(alpha.Current),
        };
    }
}

/// <summary>Wayfire's squeezimize (a minimize): into the target the app gave, else a fade (look.rs's Look::hidden).</summary>
sealed class Squeezimize : WindowEffect
{
    public Squeezimize()
        : base(EffectKinds.Minimize)
    {
    }

    protected override EffectSpec Build(EffectContext e)
    {
        if (e.HasTarget)
        {
            var squeeze = new EffectValue(EffectProp.Squeeze, 0.0, 1.0);
            return new EffectSpec
            {
                Values = { squeeze },
                Animation = WindowLooks.Triggered,
                Drawn = WindowLooks.Drawn(e.Rest, 1.0, 0.0),
                Opacity = WindowLooks.Alpha(1.0),
                Squeeze = Sym.Clamp(squeeze.Current, 0.0, 1.0),
            };
        }
        var alpha = new EffectValue(EffectProp.Opacity, 1.0, 0.0);
        return new EffectSpec
        {
            Values = { alpha },
            Animation = WindowLooks.Triggered,
            Drawn = WindowLooks.Drawn(e.Rest, 1.0, 0.0),
            Opacity = WindowLooks.Alpha(alpha.Current),
        };
    }
}

/// <summary>
/// CX2-1: a look that chooses each frame between a finite value and a value of the start's that
/// is not finite (the rest's width over 0, and 0 over 0), the finite one taken on every value the
/// grid drives (swapped: the same with the arms the other way round). The untaken value is a start
/// output that the frame reads (the recorder cuts it there), so the start program stores it; only
/// the driven values' places and the look's outputs are kokeWM's to watch.
/// </summary>
sealed class Untaken(bool swapped) : WindowEffect(EffectKinds.Open)
{
    protected override EffectSpec Build(EffectContext e)
    {
        var alpha = new EffectValue(EffectProp.Opacity, 0.0, 1.0);
        var near = alpha.Current <= 2.0;
        var infinite = e.Rest.Width / 0.0;
        var undefined = (e.Rest.Width - e.Rest.Width) / 0.0;
        var seen = WindowLooks.Alpha(alpha.Current);
        return new EffectSpec
        {
            Values = { alpha },
            Animation = WindowLooks.Triggered,
            Opacity = swapped ? Sym.Select(!near, infinite, seen) : Sym.Select(near, seen, infinite),
            Rotation = swapped ? Sym.Select(near, alpha.Current, undefined) : Sym.Select(!near, undefined, alpha.Current),
        };
    }
}
