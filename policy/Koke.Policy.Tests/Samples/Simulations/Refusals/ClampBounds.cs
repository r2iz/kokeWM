// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (CX3-2): KOKE7005 at the marked line. C#'s Math.Clamp throws when
// its low bound is above its high one; bounds known only at run time could be, so it is refused
// (SimulationMath.Clamp is the one that never throws).
using System;
using Koke.Policy.Sdk.Simulations;

namespace Refusals;

public struct S
{
    public double A;
}

public sealed class ClampBounds : WindowSimulation<S>
{
    protected override void Step(ref S s, in SimulationInput i)
    {
        s.A = Math.Clamp(i.Dt, i.Scale, 1.0); // expect KOKE7005
    }
}
