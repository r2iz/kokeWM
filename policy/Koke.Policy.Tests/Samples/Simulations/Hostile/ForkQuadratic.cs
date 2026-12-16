// SPDX-License-Identifier: GPL-3.0-or-later
// P0-1's hostile samples (the checker's, J-5444): ordinary C# that csc takes and that grew the
// spike's translator past 2 GiB or 60 s; the budget refuses each with a KOKE7xxx first.
// 64 x 1,024 iterations, a local and a run-time if in each.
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

public sealed class ForkQuadratic : WindowSimulation<S>
{

    protected override void Step(ref S s, in SimulationInput i)
    {
        for (int a = 0; a < 64; a++)
            for (int b = 0; b < 1024; b++)
            {
                double v = s.P[0].X;
                if (v < i.Pointer.X) s.A = b;
            }
    }
}
