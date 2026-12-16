// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (m7-plan 4.3): KOKE7018 at the marked line. .NET's hypot gives
// what the .NET it runs on gives; SimulationMath.Hypot is koke-ir's algorithm.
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
    public double Length;
}

public sealed class DotNetHypot : WindowSimulation<S>
{
    protected override void Step(ref S s, in SimulationInput i)
    {
        s.Length = double.Hypot(s.P[0].X, s.P[0].Y); // expect KOKE7018
    }
}
