// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Defaults;

/// <summary>
/// kokeWM's built-in look of a window as symbolic values (fx's <c>Look</c>, <c>Look::visual</c>,
/// <c>zap_scales</c> and <c>scaled_about_middle</c>, in fx's order of operations): the four values
/// fx's transitions drive together, each a channel of its own so that an interrupting effect
/// carries all four as fx carries its <c>Anim</c> of Look (J-6170), and what the window shows of
/// them.
/// </summary>
sealed class BuiltInLook
{
    /// <summary>The height of the line a zap folds a window into, and the width of its dot (fx's ZAP_LINE, logical px).</summary>
    const double ZapLine = 2.0;

    readonly EffectValue _scale, _alpha, _squeeze, _zap;

    BuiltInLook(EffectValue scale, EffectValue alpha, EffectValue squeeze, EffectValue zap)
    {
        (_scale, _alpha, _squeeze, _zap) = (scale, alpha, squeeze, zap);
    }

    /// <summary>
    /// The look from the hidden one (<paramref name="scale"/>, <paramref name="alpha"/>,
    /// <paramref name="squeeze"/>, <paramref name="zap"/>: fx's <c>Look::hidden</c> of the built-in)
    /// to the window as it is when the effect shows the window, and back when it hides it.
    /// </summary>
    public static BuiltInLook Toward(EffectContext e, Sym scale, Sym alpha, Sym squeeze, Sym zap)
    {
        EffectValue Value(EffectProp prop, Sym hidden, Sym shown) =>
            new(prop, Sym.Select(e.Showing, hidden, shown), Sym.Select(e.Showing, shown, hidden));
        return new(
            Value(EffectProp.Scale, scale, 1.0), Value(EffectProp.Opacity, alpha, 1.0),
            Value(EffectProp.Squeeze, squeeze, 0.0), Value(EffectProp.Zap, zap, 0.0));
    }

    /// <summary>The window as it is throughout (a slide's or crossfade's own values move it), still driven so that an interrupted look goes on.</summary>
    public static BuiltInLook Still() => new(
        new(EffectProp.Scale, 1.0, 1.0), new(EffectProp.Opacity, 1.0, 1.0),
        new(EffectProp.Squeeze, 0.0, 0.0), new(EffectProp.Zap, 0.0, 0.0));

    /// <summary>Its four values, in fx's order.</summary>
    public IEnumerable<EffectValue> Values => [_scale, _alpha, _squeeze, _zap];

    /// <summary>Where a window resting at <paramref name="rest"/> is drawn: scaled about its middle, folded by the zap.</summary>
    public SymRect Drawn(SymRect rest)
    {
        var scale = Sym.Max(_scale.Current, 0.0);
        var (zx, zy) = ZapScales(_zap.Current, rest);
        var (sx, sy) = (scale * zx, scale * zy);
        return SymRect.Select((sx == 1.0) & (sy == 1.0), rest, rest.ScaledAboutMiddle(sx, sy));
    }

    /// <summary>Its opacity.</summary>
    public Sym Opacity => Sym.Clamp(_alpha.Current, 0.0, 1.0);

    /// <summary>How far it is squeezed into the target, as driven: kokeWM clamps it, and squeezes nothing at 0.</summary>
    public Sym Squeeze => _squeeze.Current;

    /// <summary>The spec of an effect of this look and <paramref name="more"/> values, drawn so, timed by the trigger (else <paramref name="otherwise"/>).</summary>
    public EffectSpec Spec(UiAnimation otherwise, SymRect drawn, IEnumerable<EffectValue>? more = null, Sym? crossfade = null)
    {
        var spec = new EffectSpec
        {
            Animation = EffectMotion.FromTrigger(otherwise),
            Drawn = drawn,
            Opacity = Opacity,
            Squeeze = Squeeze,
            Crossfade = crossfade,
        };
        foreach (var value in Values.Concat(more ?? [])) spec.Values.Add(value);
        return spec;
    }

    /// <summary>A built-in's own duration and curve, for a trigger that resolves none (null: linear).</summary>
    public static UiAnimation Timed(int ms, Curve? curve) => new UiAnimation.Timed(TimeSpan.FromMilliseconds(ms), curve);

    // How a zap folded `zap` of the way scales a frame resting at `rest`: over the first half its
    // height folds into a line ZapLine high, over the second the line's width into a dot as wide.
    static (Sym, Sym) ZapScales(Sym zap, SymRect rest)
    {
        zap = Sym.Select(Sym.IsNaN(zap), 0.0, Sym.Clamp(zap, 0.0, 1.0));
        Sym Line(Sym extent) => Sym.Select(extent > ZapLine, ZapLine / extent, 1.0);
        var (dot, flat) = (Line(rest.Width), Line(rest.Height));
        var first = zap <= 0.5;
        return (Sym.Select(first, 1.0, 1.0 - (zap - 0.5) * 2.0 * (1.0 - dot)),
                Sym.Select(first, 1.0 - zap * 2.0 * (1.0 - flat), flat));
    }
}
