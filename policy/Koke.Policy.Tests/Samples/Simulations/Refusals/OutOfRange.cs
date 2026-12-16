// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (m7-plan 4.3, J-5436): KOKE7015 at the marked line.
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

public sealed class OutOfRange : WindowSimulation<S>
{

    protected override void Step(ref S s, in SimulationInput i)
    {
        for (int k = 0; k <= 16; k++) s.P[k].X = k; // expect KOKE7015
    }
}
