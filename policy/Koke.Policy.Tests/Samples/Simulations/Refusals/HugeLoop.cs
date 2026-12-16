// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (m7-plan 4.3, J-5436): KOKE7014 at the marked line.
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

public sealed class HugeLoop : WindowSimulation<S>
{

    protected override void Step(ref S s, in SimulationInput i)
    {
        for (int k = 0; k < 1_000_000_000; k++) s.P[0].X += 1; // expect KOKE7014
    }
}
