// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (CX3-3): KOKE7099 at the marked line. Config reads kokeWM's value
// for the entry's input only: here its receiver is a call (whose write to the state C# runs).
using Koke.Policy.Sdk.Simulations;

namespace Refusals;

public struct S
{
    public double A, X;
}

public sealed class ConfigReceiver : WindowSimulation<S>
{
    static SimulationInput Touch(ref S s, in SimulationInput i)
    {
        s.X = 42;
        return i;
    }

    protected override void Step(ref S s, in SimulationInput i)
    {
        s.A = Touch(ref s, in i).Config("effects.wobbly.k"); // expect KOKE7099
    }
}
