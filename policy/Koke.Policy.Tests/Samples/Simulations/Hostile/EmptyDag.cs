// SPDX-License-Identifier: GPL-3.0-or-later
// CX3-1: a state of structs that hold no value, each holding the one before twice (a binary DAG
// of 61 types, 2^60 paths from the state to E0). Its layout is cheap (each type laid out once);
// a walk of its lanes' names that went into every field went down every path.
using Koke.Policy.Sdk.Simulations;

namespace Hostile;

public struct E0
{
}

public struct E1
{
    public E0 A, B;
}

public struct E2
{
    public E1 A, B;
}

public struct E3
{
    public E2 A, B;
}

public struct E4
{
    public E3 A, B;
}

public struct E5
{
    public E4 A, B;
}

public struct E6
{
    public E5 A, B;
}

public struct E7
{
    public E6 A, B;
}

public struct E8
{
    public E7 A, B;
}

public struct E9
{
    public E8 A, B;
}

public struct E10
{
    public E9 A, B;
}

public struct E11
{
    public E10 A, B;
}

public struct E12
{
    public E11 A, B;
}

public struct E13
{
    public E12 A, B;
}

public struct E14
{
    public E13 A, B;
}

public struct E15
{
    public E14 A, B;
}

public struct E16
{
    public E15 A, B;
}

public struct E17
{
    public E16 A, B;
}

public struct E18
{
    public E17 A, B;
}

public struct E19
{
    public E18 A, B;
}

public struct E20
{
    public E19 A, B;
}

public struct E21
{
    public E20 A, B;
}

public struct E22
{
    public E21 A, B;
}

public struct E23
{
    public E22 A, B;
}

public struct E24
{
    public E23 A, B;
}

public struct E25
{
    public E24 A, B;
}

public struct E26
{
    public E25 A, B;
}

public struct E27
{
    public E26 A, B;
}

public struct E28
{
    public E27 A, B;
}

public struct E29
{
    public E28 A, B;
}

public struct E30
{
    public E29 A, B;
}

public struct E31
{
    public E30 A, B;
}

public struct E32
{
    public E31 A, B;
}

public struct E33
{
    public E32 A, B;
}

public struct E34
{
    public E33 A, B;
}

public struct E35
{
    public E34 A, B;
}

public struct E36
{
    public E35 A, B;
}

public struct E37
{
    public E36 A, B;
}

public struct E38
{
    public E37 A, B;
}

public struct E39
{
    public E38 A, B;
}

public struct E40
{
    public E39 A, B;
}

public struct E41
{
    public E40 A, B;
}

public struct E42
{
    public E41 A, B;
}

public struct E43
{
    public E42 A, B;
}

public struct E44
{
    public E43 A, B;
}

public struct E45
{
    public E44 A, B;
}

public struct E46
{
    public E45 A, B;
}

public struct E47
{
    public E46 A, B;
}

public struct E48
{
    public E47 A, B;
}

public struct E49
{
    public E48 A, B;
}

public struct E50
{
    public E49 A, B;
}

public struct E51
{
    public E50 A, B;
}

public struct E52
{
    public E51 A, B;
}

public struct E53
{
    public E52 A, B;
}

public struct E54
{
    public E53 A, B;
}

public struct E55
{
    public E54 A, B;
}

public struct E56
{
    public E55 A, B;
}

public struct E57
{
    public E56 A, B;
}

public struct E58
{
    public E57 A, B;
}

public struct E59
{
    public E58 A, B;
}

public struct E60
{
    public E59 A, B;
}

public sealed class EmptyDag : WindowSimulation<E60>
{
    protected override void Step(ref E60 s, in SimulationInput i)
    {
    }
}
