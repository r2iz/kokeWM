// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): binds Mod+E and declares 59 small effects of its own, which leave no room in
// the contract's 64 for the default package's six (stage 4): its Build throws unless it opts out.
using System.Linq;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;

public static class DeclaresTooManyEffects
{
    sealed class Fade : WindowEffect
    {
        public Fade()
            : base(EffectKinds.Open)
        {
        }

        protected override EffectSpec Build(EffectContext e)
        {
            var alpha = new EffectValue(EffectProp.Opacity, 0.0, 1.0);
            return new EffectSpec { Values = { alpha }, Opacity = alpha.Current };
        }
    }

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Bind("Mod+E", c => c.Spawn("effects"))
        .Effects(Enumerable.Range(0, 59).Select(_ => (WindowEffect)new Fade()).ToArray())
        .Build();
}
