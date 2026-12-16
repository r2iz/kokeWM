// SPDX-License-Identifier: GPL-3.0-or-later
// CX3-1: an inline array of int.MaxValue elements that hold no value. It holds no lane, so it
// passes the lanes' cap; laying it out or naming its lanes element by element took 2^31 steps.
using System.Runtime.CompilerServices;
using Koke.Policy.Sdk.Simulations;

namespace Hostile;

public struct Nothing
{
}

[InlineArray(int.MaxValue)]
public struct Huge
{
    Nothing _e;
}

public struct S
{
    public Huge H;
    public double A;
}

public sealed class EmptyInlineArray : WindowSimulation<S>
{
    protected override void Step(ref S s, in SimulationInput i)
    {
        s.A = i.Dt;
    }
}
