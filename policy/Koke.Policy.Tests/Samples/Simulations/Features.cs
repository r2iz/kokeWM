// SPDX-License-Identifier: GPL-3.0-or-later
// The translator's constructs (m7-plan 4.3), each once, in one simulation of its tests: the
// built-in table, struct methods and ref locals, out parameters, the simulation's own helper,
// nested constant loops, i32 arithmetic, bools, && without side effects, ?: with them, a
// run-time if whose both arms write inside another's arm.
using System.Runtime.CompilerServices;
using Koke.Policy.Sdk.Simulations;

namespace Samples;

[InlineArray(3)]
public struct Three
{
    double _e;
}

public struct Spin
{
    public double Angle;
    public double Rate;

    public void Advance(double dt) => Angle = SimulationMath.RemEuclid(Angle + Rate * dt, 2 * Math.PI);

    public readonly double Facing() => Math.Cos(Angle);
}

public struct FeatureState
{
    public Spin Spin;
    public Three Samples;
    public Vec2 Point;
    public Edges Box;
    public int Count;
    public int Code;
    public bool Flag;
    public double Rounded;
    public double Away;
    public double Angle;
    public double Sum;
}

public sealed class Features : WindowSimulation<FeatureState>
{
    const double Gain = 0.25;

    static double Smooth(double x) => x * x * (3 - 2 * x);

    static void Split(double value, out double whole, out double part)
    {
        whole = Math.Floor(value);
        part = value - whole;
    }

    double Twice(double x) => 2 * x;

    protected override void Init(ref FeatureState s, in SimulationInput i)
    {
        s.Spin.Rate = 1.5;
        s.Box = i.Rest;
        s.Point = s.Box.TopLeft;
        s.Code = 7;
    }

    protected override void Step(ref FeatureState s, in SimulationInput i)
    {
        s.Spin.Advance(i.Dt);
        ref var first = ref s.Samples[0];
        first = s.Spin.Facing();
        for (int row = 0; row < 3; row++)
            for (int col = 0; col < 2; col++)
                s.Samples[row] += Gain * (row * 2 + col);
        s.Count++;
        s.Count = s.Count % 5 + s.Code / 2 - Math.Min(s.Count, 3) + Math.Max(-s.Count, -9) * 3;
        s.Flag = s.Samples[1] > 1.0 && i.Scale >= 1.0 || !(s.Count == 2) ^ s.Flag;
        double t = Math.Clamp(s.Samples[2] / 10.0, 0, 1);
        s.Rounded = Math.Round(s.Samples[1] * 2.5);
        s.Away = Math.Round(s.Samples[1] * 2.5, MidpointRounding.AwayFromZero);
        s.Angle = Math.Atan2(i.Pointer.Y - s.Point.Y, i.Pointer.X - s.Point.X) + Math.Tan(t * 0.5);
        Split(s.Sum + i.Dt * 7.3, out double whole, out double part);
        double grown = s.Flag ? Twice(part) : (s.Count += 1) * 0.5;
        s.Sum = whole + Smooth(t) + grown + Math.Sqrt(Math.Abs(s.Angle)) + Math.Exp(-t) + Math.Sin(t);
        if (double.IsNaN(s.Sum)) s.Sum = 0;
        if (i.Scale > 1.5)
        {
            if (s.Count > 2) s.Code = 1;
            else s.Code = 2;
        }
        if (s.Box.Width > s.Box.Height)
        {
            s.Point += new Vec2(1, 0) * i.Dt;
        }
        else
        {
            s.Point -= -new Vec2(0, 1) / 2;
        }
    }

    protected override void Grab(ref FeatureState s, in SimulationInput i)
    {
        s.Point = i.Anchor;
        s.Flag = true;
    }

    protected override void Scale(ref FeatureState s, in SimulationInput i)
    {
        s.Spin.Rate *= i.Scale;
    }

    protected override void Jump(ref FeatureState s, in SimulationInput i)
    {
        s.Box = i.Rest;
        s.Point = new Vec2(i.Rest.Left, i.Rest.Bottom);
    }
}
