// SPDX-License-Identifier: MIT AND HPND-sell-variant
// SPDX-FileCopyrightText: 2026 sim1222
//
// The spring model (the 4×4 grid of objects joined by springs, its forces, the friction,
// the mass, the nearest object as the anchor of a grab and the grab's kick) is ported from
// Compiz's wobbly.c, as carried by Wayfire's plugins/wobbly/wobbly.c (commit 4c34a7bf),
// under this notice:
//
// Copyright © 2005 Novell, Inc.
// Copyright © 2014 Scott Moreau
//
// Permission to use, copy, modify, distribute, and sell this software
// and its documentation for any purpose is hereby granted without
// fee, provided that the above copyright notice appear in all copies
// and that both that copyright notice and this permission notice
// appear in supporting documentation, and that the name of
// Novell, Inc. not be used in advertising or publicity pertaining to
// distribution of the software without specific, written prior permission.
// Novell, Inc. makes no representations about the suitability of this
// software for any purpose. It is provided "as is" without express or
// implied warranty.
//
// NOVELL, INC. DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE,
// INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS, IN
// NO EVENT SHALL NOVELL, INC. BE LIABLE FOR ANY SPECIAL, INDIRECT OR
// CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
// OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
// NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION
// WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
//
// Author: David Reveman <davidr@novell.com>
//         Scott Moreau <oreaus@gmail.com>
//
// Spring model implemented by Kristian Hogsberg.
//
// kokeWM's changes: as koke_anim's wobbly.rs (crates/koke-anim/src/wobbly.rs), whose operations
// this file follows in their order: the integration runs on kokeWM's 1/240 s grid instead of
// 15 ms steps, and the anchor stays pinned after a release, so that the mesh settles on the
// window's logical rectangle. kokeWM's rest rule (the threshold, the snap to the rectangle,
// the grid and the held states) is kokeWM's, not this simulation's.
using System.Runtime.CompilerServices;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Defaults;

/// <summary>The 16 control points of a <see cref="Wobbly"/>, row by row from the top-left.</summary>
[InlineArray(16)]
public struct WobblyPoints
{
    Vec2 _point;
}

/// <summary>A <see cref="Wobbly"/>'s state: each control point's place (global logical px) and velocity (px per 15 ms step), and the anchor.</summary>
public struct WobblyState
{
    /// <summary>Where each control point is.</summary>
    public WobblyPoints Position;

    /// <summary>How fast each moves, in Compiz's unit (px per 15 ms step).</summary>
    public WobblyPoints Velocity;

    /// <summary>The control point pinned to its place on the rest rectangle.</summary>
    public int Anchor;
}

/// <summary>
/// kokeWM's wobbly windows (ADR-032 decision 14, m7-plan 4.5): Compiz's 4×4 grid of control
/// points joined by springs, as koke_anim's model has it, operation for operation, so that its
/// trajectories are koke_anim's bit for bit. Its friction and spring constant are config.toml's
/// <c>[effects.wobbly]</c>, which kokeWM gives it; the default package declares it with a rule
/// that every window wobbles while <c>effects.wobbly.enabled</c> holds
/// (<see cref="DefaultEffects.Package"/>).
/// </summary>
public sealed class Wobbly : WindowSimulation<WobblyState>
{
    const int Grid = 4, Points = Grid * Grid;
    // Wayfire's (and Compiz's) mass of a control point.
    const double Mass = 15.0;
    // The model's unit of time: Compiz's step of 15 ms; velocities are px per step.
    const double ModelStepSecs = 0.015;
    // One grid step (1/240 s) in model steps.
    const double H = 1.0 / (240.0 * ModelStepSecs);
    // The velocity Compiz's grab gives the anchor's neighbours, per px of spring length.
    const double GrabKick = 0.05;
    // The control point Compiz anchors before the first grab: the middle of the grid.
    const int MiddleAnchor = Grid * ((Grid - 1) / 2) + (Grid - 1) / 2;

    /// <summary>A new wobbly simulation of the default package's mark.</summary>
    public Wobbly()
    {
        Mesh = new SimulationMesh("Position", "Velocity") { VelocityUnit = 1 / ModelStepSecs };
        Reach = SimulationDeclaration.MaxReach;
        DefaultPackage = true;
    }

    // Control point p's place relative to the rest rectangle's top-left: thirds of its size.
    static Vec2 Offset(int p, in SimulationInput i) =>
        new(p % Grid * i.Rest.Width / (Grid - 1), p / Grid * i.Rest.Height / (Grid - 1));

    static Vec2 RestPlace(int p, in SimulationInput i)
    {
        var offset = Offset(p, in i);
        return new(i.Rest.Left + offset.X, i.Rest.Top + offset.Y);
    }

    /// <inheritdoc/>
    protected override void Init(ref WobblyState s, in SimulationInput i)
    {
        for (int p = 0; p < Points; p++)
        {
            s.Position[p] = RestPlace(p, in i);
            s.Velocity[p] = Vec2.Zero;
        }
        s.Anchor = MiddleAnchor;
    }

    // The spring from a to b pulls each towards their rest offset with half of springK.
    static void Spring(ref WobblyState s, ref WobblyPoints force, int a, int b, double springK, in SimulationInput i)
    {
        var restA = Offset(a, in i);
        var restB = Offset(b, in i);
        double stretchX = s.Position[b].X - s.Position[a].X - (restB.X - restA.X);
        double stretchY = s.Position[b].Y - s.Position[a].Y - (restB.Y - restA.Y);
        double pullX = springK * 0.5 * stretchX;
        double pullY = springK * 0.5 * stretchY;
        force[a] = new Vec2(force[a].X + pullX, force[a].Y + pullY);
        force[b] = new Vec2(force[b].X - pullX, force[b].Y - pullY);
    }

    /// <summary>One grid step of Compiz's model: the springs pull, friction slows every point, and the anchor stays on its place on the rest rectangle.</summary>
    protected override void Step(ref WobblyState s, in SimulationInput i)
    {
        double friction = i.Config("effects.wobbly.friction");
        double springK = i.Config("effects.wobbly.spring_k");
        WobblyPoints force = default;
        for (int a = 0; a < Points; a++)
        {
            if (a % Grid + 1 < Grid) Spring(ref s, ref force, a, a + 1, springK, in i);
            if (a + Grid < Points) Spring(ref s, ref force, a, a + Grid, springK, in i);
        }
        for (int p = 0; p < Points; p++)
        {
            double vx = s.Velocity[p].X + H * (force[p].X - friction * s.Velocity[p].X) / Mass;
            double vy = s.Velocity[p].Y + H * (force[p].Y - friction * s.Velocity[p].Y) / Mass;
            double x = s.Position[p].X + H * vx;
            double y = s.Position[p].Y + H * vy;
            bool pinned = p == s.Anchor;
            s.Position[p] = pinned ? RestPlace(p, in i) : new Vec2(x, y);
            s.Velocity[p] = pinned ? Vec2.Zero : new Vec2(vx, vy);
        }
    }

    /// <summary>The pointer grabs the window at the anchor input: the nearest control point becomes the anchor, and its neighbours get Compiz's kick.</summary>
    protected override void Grab(ref WobblyState s, in SimulationInput i)
    {
        int nearest = 0;
        double best = SimulationMath.Hypot(s.Position[0].X - i.Anchor.X, s.Position[0].Y - i.Anchor.Y);
        for (int p = 1; p < Points; p++)
        {
            double distance = SimulationMath.Hypot(s.Position[p].X - i.Anchor.X, s.Position[p].Y - i.Anchor.Y);
            if (distance < best)
            {
                best = distance;
                nearest = p;
            }
        }
        s.Anchor = nearest;
        for (int a = 0; a < Points; a++)
        {
            if (a % Grid + 1 < Grid) Kick(ref s, a, a + 1, nearest, in i);
            if (a + Grid < Points) Kick(ref s, a, a + Grid, nearest, in i);
        }
    }

    // The spring from a to b kicks the end that is not the anchor, along its length.
    static void Kick(ref WobblyState s, int a, int b, int anchor, in SimulationInput i)
    {
        var restA = Offset(a, in i);
        var restB = Offset(b, in i);
        double lengthX = restB.X - restA.X;
        double lengthY = restB.Y - restA.Y;
        if (a == anchor)
        {
            s.Velocity[b] = new Vec2(s.Velocity[b].X + -1.0 * lengthX * GrabKick, s.Velocity[b].Y + -1.0 * lengthY * GrabKick);
        }
        else if (b == anchor)
        {
            s.Velocity[a] = new Vec2(s.Velocity[a].X + 1.0 * lengthX * GrabKick, s.Velocity[a].Y + 1.0 * lengthY * GrabKick);
        }
    }

    /// <summary>The window follows the pointer: kokeWM moves the rest rectangle, and the anchor follows it in the next step.</summary>
    protected override void Drag(ref WobblyState s, in SimulationInput i)
    {
    }

    /// <summary>The pointer lets go; the anchor stays where the rest rectangle puts it.</summary>
    protected override void Release(ref WobblyState s, in SimulationInput i)
    {
    }

    /// <summary>The rest rectangle changed size: the springs take its size, and the mesh wobbles into it.</summary>
    protected override void Resize(ref WobblyState s, in SimulationInput i)
    {
    }

    /// <summary>The output's scale changed: only kokeWM's rest rule reads it.</summary>
    protected override void Scale(ref WobblyState s, in SimulationInput i)
    {
    }

    /// <summary>A forced rest (a jump of the clock, a catch-up past kokeWM's caps): the mesh rests on the rest rectangle, its anchor kept; a window the pointer holds stays grabbed with no new kick, as koke_anim's model does.</summary>
    protected override void Jump(ref WobblyState s, in SimulationInput i)
    {
        for (int p = 0; p < Points; p++)
        {
            s.Position[p] = RestPlace(p, in i);
            s.Velocity[p] = Vec2.Zero;
        }
    }
}
