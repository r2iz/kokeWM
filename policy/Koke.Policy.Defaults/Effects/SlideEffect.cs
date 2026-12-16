// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Defaults;

/// <summary>
/// Wayfire's vswitch, the default package's group switch (stands for <see cref="Effect.Slide"/>):
/// an output's groups lie on a wall a cell apart (its size and the gap: kokeWM's model, m7-plan
/// 4.4), and the view moves from the group shown before to the one shown now, so that the windows
/// the switch hid slide out ahead of those it showed. The view is driven across and down, in
/// logical pixels from the group shown now; a window is drawn moved by its group's place on the
/// wall less the view. By the trigger's duration and curve, else 300 ms of Wayfire's circle.
/// </summary>
public sealed class SlideEffect : WindowEffect
{
    /// <summary>The view's channels, across and down (logical pixels).</summary>
    static readonly EffectProp ViewX = EffectProp.User(1, EffectPrecision.Px), ViewY = EffectProp.User(2, EffectPrecision.Px);

    /// <summary>The default package's slide, of the windows of a group switch.</summary>
    public SlideEffect()
        : base(EffectKinds.GroupSwitch)
    {
        DefaultPackage = true;
        StandsFor = Effect.Slide;
    }

    /// <inheritdoc/>
    protected override EffectSpec Build(EffectContext e)
    {
        var look = BuiltInLook.Still();
        var before = -e.Switch;
        var x = new EffectValue(ViewX, before.X, 0.0);
        var y = new EffectValue(ViewY, before.Y, 0.0);
        var wall = SymVec2.Select(e.Showing, new SymVec2(0.0, 0.0), before);
        var offset = wall - new SymVec2(x.Current, y.Current);
        var drawn = look.Drawn(e.Rest);
        var moved = SymRect.Select((offset.X == 0.0) & (offset.Y == 0.0), drawn, drawn.Moved(offset));
        return look.Spec(BuiltInLook.Timed(300, Curve.WayfireCircle), moved, [x, y]);
    }
}
