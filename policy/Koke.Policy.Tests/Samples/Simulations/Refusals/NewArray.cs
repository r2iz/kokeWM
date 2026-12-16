// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (m7-plan 4.3, J-5436): KOKE7004 at the marked line.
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

public sealed class NewArray : WindowSimulation<S>
{

    protected override void Step(ref S s, in SimulationInput i)
    {
        var a = new double[16]; // expect KOKE7004
        s.P[0].X = a.Length;
    }
}
