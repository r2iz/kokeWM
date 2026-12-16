// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Policy.Tests.Effects;

/// <summary>
/// kokeWM's built-in looks as fx computes them, on plain doubles in fx's order of operations
/// (KC/fx/look.rs: <c>Look::visual</c>, <c>zap_scales</c>, <c>scaled_about_middle</c>;
/// KC/fx/crossfade.rs: <c>between</c> and the mix; KC/fx/slide.rs: the offset of a window from
/// its wall and <c>moved</c>; koke-geom's <c>Rect::new</c>, whose right edge is its left plus its
/// width), so that the default package's effects can be held to the values fx draws today. A
/// rectangle is its edges: left, top, right, bottom.
/// </summary>
static class FxLook
{
    /// <summary>look.rs's ZAP_LINE.</summary>
    const double ZapLine = 2.0;

    /// <summary>A built-in look's values.</summary>
    public readonly record struct Look(double Scale, double Alpha, double Squeeze, double Zap)
    {
        /// <summary>The window as it is.</summary>
        public static Look Identity => new(1.0, 1.0, 0.0, 0.0);
    }

    /// <summary>What a frame shows of a look: the drawn edges, the alpha, and how far it is squeezed (null: not).</summary>
    public readonly record struct Visual(double[] Drawn, double Alpha, double? Squeeze);

    /// <summary><c>Look::visual</c> of <paramref name="look"/> for a window resting at <paramref name="rest"/>.</summary>
    public static Visual Of(Look look, double[] rest)
    {
        double alpha = Clamp(look.Alpha, 0.0, 1.0);
        double scale = Max(look.Scale, 0.0);
        var (zx, zy) = ZapScales(look.Zap, rest);
        var (sx, sy) = (scale * zx, scale * zy);
        var drawn = sx == 1.0 && sy == 1.0 ? rest : ScaledAboutMiddle(rest, sx, sy);
        double? squeeze = look.Squeeze != 0.0 ? Clamp(look.Squeeze, 0.0, 1.0) : null;
        return new(drawn, alpha, squeeze);
    }

    /// <summary>crossfade.rs's <c>between</c>: <paramref name="t"/> of the way from <paramref name="from"/> to <paramref name="to"/>.</summary>
    public static double[] Between(double[] from, double[] to, double t)
    {
        double Lerp(double a, double b) => a + (b - a) * t;
        double w = Lerp(Width(from), Width(to)), h = Lerp(Height(from), Height(to));
        if (!(w >= 0.0 && h >= 0.0 && double.IsFinite(w) && double.IsFinite(h))) return to;
        return New(Lerp(from[0], to[0]), Lerp(from[1], to[1]), w, h) ?? to;
    }

    /// <summary>The crossfade's mix at <paramref name="progress"/> (clamped) from a fresh start.</summary>
    public static double Mix(double progress)
    {
        const double mixFrom = 0.0;
        return mixFrom + (1.0 - mixFrom) * Clamp(progress, 0.0, 1.0);
    }

    /// <summary>slide.rs's <c>moved</c>: <paramref name="rect"/> moved by (<paramref name="dx"/>, <paramref name="dy"/>).</summary>
    public static double[] Moved(double[] rect, double dx, double dy) =>
        dx == 0.0 && dy == 0.0 ? rect : New(rect[0] + dx, rect[1] + dy, Width(rect), Height(rect)) ?? rect;

    /// <summary>Rust's <c>f64::clamp</c>.</summary>
    public static double Clamp(double v, double low, double high) => v < low ? low : v > high ? high : v;

    // Rust's f64::max: the other where one is NaN.
    static double Max(double a, double b) => double.IsNaN(a) ? b : double.IsNaN(b) ? a : Math.Max(a, b);

    static double Width(double[] r) => r[2] - r[0];

    static double Height(double[] r) => r[3] - r[1];

    // koke-geom's Rect::new: null where it is no rectangle.
    static double[]? New(double x, double y, double w, double h)
    {
        double right = x + w, bottom = y + h;
        bool finite = double.IsFinite(x) && double.IsFinite(y) && double.IsFinite(right) && double.IsFinite(bottom);
        return finite && right >= x && bottom >= y ? [x, y, right, bottom] : null;
    }

    static (double, double) ZapScales(double zap, double[] rest)
    {
        zap = double.IsNaN(zap) ? 0.0 : Clamp(zap, 0.0, 1.0);
        double Line(double extent) => extent > ZapLine ? ZapLine / extent : 1.0;
        var (dot, flat) = (Line(Width(rest)), Line(Height(rest)));
        return zap <= 0.5 ? (1.0, 1.0 - zap * 2.0 * (1.0 - flat)) : (1.0 - (zap - 0.5) * 2.0 * (1.0 - dot), flat);
    }

    static double[] ScaledAboutMiddle(double[] rect, double sx, double sy)
    {
        var (w, h) = (Width(rect) * sx, Height(rect) * sy);
        var (mx, my) = (rect[0] + Width(rect) / 2.0, rect[1] + Height(rect) / 2.0);
        bool sized = w >= 0.0 && h >= 0.0 && double.IsFinite(w) && double.IsFinite(h);
        var (sw, sh) = sized ? (w, h) : (Width(rect), Height(rect));
        return New(mx - w / 2.0, my - h / 2.0, sw, sh) ?? rect;
    }
}
