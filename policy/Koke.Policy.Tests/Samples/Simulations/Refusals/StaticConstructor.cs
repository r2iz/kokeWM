// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (CX3-6): KOKE7007 at the marked line. Calling a method of a type
// with a static constructor first runs it (here it throws: TypeInitializationException).
using System;
using Koke.Policy.Sdk.Simulations;

namespace Refusals;

public struct S
{
    public double A;
}

public static class Hidden
{
    static Hidden()
    {
        throw new InvalidOperationException("not today");
    }

    public static double Twice(double x) => x * 2;
}

public sealed class StaticConstructor : WindowSimulation<S>
{
    protected override void Step(ref S s, in SimulationInput i)
    {
        s.A = Hidden.Twice(i.Dt); // expect KOKE7007
    }
}
