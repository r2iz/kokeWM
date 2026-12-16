// SPDX-License-Identifier: GPL-3.0-or-later
// P0-1's hostile samples (the checker's, J-5444): ordinary C# that csc takes and that grew the
// spike's translator past 2 GiB or 60 s; the budget refuses each with a KOKE7xxx first.
// Two nested constant loops of 4,000 (16M iterations), a local in each, no IR.
using System.Runtime.CompilerServices;
using Koke.Policy.Sdk.Simulations;

namespace Hostile;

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

public sealed class NestedLoops2 : WindowSimulation<S>
{

    protected override void Step(ref S s, in SimulationInput i)
    {
        for (int a = 0; a < 4000; a++)
            for (int b = 0; b < 4000; b++) { int t = a + b; }
    }
}
