// SPDX-License-Identifier: GPL-3.0-or-later
// P0-1's ForkSmall (a plausible user loop): one loop of 4,096 iterations with a local and a
// run-time if in each. The translator takes it (the budget's edge), and its compile is the
// slowest correct sample of the deadline's measure.
using Koke.Policy.Sdk.Simulations;

namespace Samples;

public struct LoopState
{
    public double X;
    public int A;
}

public sealed class Loop4096 : WindowSimulation<LoopState>
{
    protected override void Step(ref LoopState s, in SimulationInput i)
    {
        for (int b = 0; b < 4096; b++)
        {
            double v = s.X + b;
            if (v < i.Pointer.X) s.A = b;
        }
    }
}
