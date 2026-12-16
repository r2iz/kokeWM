// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (m7-plan 4.3, J-5436): KOKE7099 at the marked line.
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

public sealed class RunTimeDivision : WindowSimulation<S>
{

    protected override void Step(ref S s, in SimulationInput i)
    {
        s.A = 100 / s.A; // expect KOKE7099
    }
}
