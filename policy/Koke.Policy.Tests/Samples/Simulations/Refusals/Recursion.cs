// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (m7-plan 4.3, J-5436): KOKE7001 at the marked line.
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

public sealed class Recursion : WindowSimulation<S>
{
    static double Fall(double x, int n) => n == 0 ? x : Fall(x * 0.5, n - 1); // expect KOKE7001
    protected override void Step(ref S s, in SimulationInput i)
    {
        s.P[0].X = Fall(s.P[0].X, 3);
    }
}
