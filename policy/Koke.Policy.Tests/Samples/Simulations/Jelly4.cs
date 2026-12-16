// SPDX-License-Identifier: GPL-3.0-or-later
// A wobbly-like simulation of the translator's tests (m7-plan 4.3, S2): a 4x4 grid of points on
// springs to their right and lower neighbours, damped, the grabbed point held at the pointer.
// Not kokeWM's wobbly (the default package's, S4): a sample of the C# the translator takes.
using System.Runtime.CompilerServices;
using Koke.Policy.Sdk.Simulations;

namespace Samples;

[InlineArray(16)]
public struct Points16
{
    Vec2 _e;
}

public struct Jelly4State
{
    public Points16 Position;
    public Points16 Velocity;
    public int Anchor;
    public bool Held;
}

public sealed class Jelly4 : WindowSimulation<Jelly4State>
{
    const int Side = 4, Count = Side * Side;
    const double Mass = 15, Friction = 3;

    static Vec2 Rest(int p, in SimulationInput i) =>
        new(i.Rest.Left + (p % Side) * i.Rest.Width / (Side - 1), i.Rest.Top + (p / Side) * i.Rest.Height / (Side - 1));

    static void Spring(ref Jelly4State m, ref Points16 force, int a, int b, double k, in SimulationInput i)
    {
        var stretch = m.Position[b] - m.Position[a] - (Rest(b, in i) - Rest(a, in i));
        force[a] += k * stretch;
        force[b] -= k * stretch;
    }

    protected override void Init(ref Jelly4State m, in SimulationInput i)
    {
        for (int p = 0; p < Count; p++)
        {
            m.Position[p] = Rest(p, in i);
            m.Velocity[p] = Vec2.Zero;
        }
        m.Anchor = Side + 1;
        m.Held = false;
    }

    protected override void Step(ref Jelly4State m, in SimulationInput i)
    {
        double k = i.Config("effects.wobbly.spring_k");
        Points16 force = default;
        for (int a = 0; a < Count; a++)
        {
            if (a % Side + 1 < Side) Spring(ref m, ref force, a, a + 1, k, in i);
            if (a + Side < Count) Spring(ref m, ref force, a, a + Side, k, in i);
        }
        double h = i.Dt / 0.015;
        for (int p = 0; p < Count; p++)
        {
            bool pinned = m.Held && p == m.Anchor;
            var v = m.Velocity[p] + h * (force[p] - Friction * m.Velocity[p]) / Mass;
            m.Velocity[p] = pinned ? Vec2.Zero : v;
            m.Position[p] = pinned ? m.Position[p] : m.Position[p] + h * v;
        }
    }

    protected override void Grab(ref Jelly4State m, in SimulationInput i)
    {
        int nearest = 0;
        double best = SimulationMath.Hypot(m.Position[0].X - i.Anchor.X, m.Position[0].Y - i.Anchor.Y);
        for (int p = 1; p < Count; p++)
        {
            double d = SimulationMath.Hypot(m.Position[p].X - i.Anchor.X, m.Position[p].Y - i.Anchor.Y);
            if (d < best)
            {
                best = d;
                nearest = p;
            }
        }
        m.Anchor = nearest;
        m.Held = true;
    }

    protected override void Drag(ref Jelly4State m, in SimulationInput i)
    {
        for (int p = 0; p < Count; p++)
        {
            if (p == m.Anchor) m.Position[p] = m.Position[p] + (i.Pointer - i.Anchor) * Math.Clamp(i.Scale, 0.5, 2.0) / i.Scale;
        }
    }

    protected override void Release(ref Jelly4State m, in SimulationInput i)
    {
        m.Held = false;
        for (int p = 0; p < Count; p++) m.Velocity[p] = m.Velocity[p] + i.PointerVelocity * (i.Dt * 0.5);
    }
}
