// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): binds Mod+E and declares 17 effects of about 64 KiB each (two programs of 32 KiB): past the contract's 1 MiB frame, so that the host does not send them
// (stage 4).
using System.Linq;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;

public static class DeclaresTooManyEffectBytes
{
    sealed class Chain : WindowEffect
    {
        public Chain()
            : base(EffectKinds.Open)
        {
        }

        // Two programs of about 32 KiB, each within kokeWM's cost of an effect's program (4,096 units).
        protected override EffectSpec Build(EffectContext e)
        {
            Sym from = e.ZoomFrom, look = e.Time;
            for (int i = 0; i < 2000; i++)
            {
                from = from * 1.5 + e.ZoomFrom;
                look = look * 1.5 + e.Time;
            }
            return new EffectSpec { Values = { new EffectValue(EffectProp.Scale, from, 1.0) }, Opacity = look };
        }
    }

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Bind("Mod+E", c => c.Spawn("effects"))
        .Effects(Enumerable.Range(0, 17).Select(_ => (WindowEffect)new Chain()).ToArray())
        .Build();
}
