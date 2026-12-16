// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (m7-plan 4.3, J-5436): KOKE7002 at the marked line.
using System.Runtime.CompilerServices;
using Koke.Policy.Sdk.Simulations;

namespace Refusals;

[InlineArray(16)]
public struct Points
{
    Vec2 _e;
}

public struct S
{
    public Points P;
    public int A;
}

public sealed class While : WindowSimulation<S>
{

    protected override void Step(ref S s, in SimulationInput i)
    {
        while (s.P[0].X > 1) s.P[0].X *= 0.5; // expect KOKE7002
    }
}
