// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Defaults;

/// <summary>
/// Wayfire's grid crossfade, the default package's state change (stands for
/// <see cref="Effect.Crossfade"/>): the window moves edge by edge from where it rested before the
/// change to where it rests now as its old content fades into the new. By the trigger's duration
/// and curve, else 300 ms of Wayfire's circle.
/// </summary>
public sealed class CrossfadeEffect : WindowEffect
{
    /// <summary>The progress's channel.</summary>
    static readonly EffectProp Progress = EffectProp.User(3, EffectPrecision.Fraction);

    /// <summary>The default package's crossfade, of a window whose state changes.</summary>
    public CrossfadeEffect()
        : base(EffectKinds.State)
    {
        Input = EffectInput.OldAndNew;
        DefaultPackage = true;
        StandsFor = Effect.Crossfade;
    }

    /// <inheritdoc/>
    protected override EffectSpec Build(EffectContext e)
    {
        var look = BuiltInLook.Still();
        var progress = new EffectValue(Progress, 0.0, 1.0);
        var t = Sym.Clamp(progress.Current, 0.0, 1.0);
        Sym mixFrom = 0.0;
        return look.Spec(BuiltInLook.Timed(300, Curve.WayfireCircle), Between(e.Old, e.Rest, t), [progress], mixFrom + (1.0 - mixFrom) * t);
    }

    // `t` of the way from `from` to `to`, edge by edge as fx's crossfade has it: the left and top
    // edges and the size, the right and bottom edges from them.
    static SymRect Between(SymRect from, SymRect to, Sym t)
    {
        Sym Lerp(Sym a, Sym b) => a + (b - a) * t;
        return SymRect.FromOrigin(Lerp(from.Left, to.Left), Lerp(from.Top, to.Top), Lerp(from.Width, to.Width), Lerp(from.Height, to.Height));
    }
}
