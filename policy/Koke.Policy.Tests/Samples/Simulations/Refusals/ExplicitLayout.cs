// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (CX3-4): KOKE7013 at the marked line. A struct of explicit layout
// may overlap its fields (here A and B), which the translator's lanes cannot hold; the state's
// type is laid out for the simulation, so the error is the simulation's.
using System.Runtime.InteropServices;
using Koke.Policy.Sdk.Simulations;

namespace Refusals;

[StructLayout(LayoutKind.Explicit)]
public struct Overlap
{
    [FieldOffset(0)] public double A;
    [FieldOffset(0)] public double B;
}

public struct S
{
    public Overlap P;
    public double X;
}

public sealed class ExplicitLayout : WindowSimulation<S> // expect KOKE7013
{
    protected override void Step(ref S s, in SimulationInput i)
    {
        s.P.A = 1;
        s.P.B = 2;
        s.X = s.P.A;
    }
}
