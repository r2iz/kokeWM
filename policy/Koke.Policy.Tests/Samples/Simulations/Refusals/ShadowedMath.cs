// SPDX-License-Identifier: GPL-3.0-or-later
// A refusal of the translator (CX3-5): KOKE7005 at the marked line. The source's own System.Math
// is the one C# calls (warning CS0436): its Sqrt is the compilation's method, inlined and checked,
// not the built-in sqrt.
using Koke.Policy.Sdk.Simulations;

namespace System
{
    public static class Math
    {
        public static double Sqrt(double x)
        {
            throw new InvalidOperationException("no square roots here"); // expect KOKE7005
        }
    }
}

namespace Refusals
{
    public struct S
    {
        public double A;
    }

    public sealed class ShadowedMath : WindowSimulation<S>
    {
        protected override void Step(ref S s, in SimulationInput i)
        {
            s.A = System.Math.Sqrt(i.Dt);
        }
    }
}
