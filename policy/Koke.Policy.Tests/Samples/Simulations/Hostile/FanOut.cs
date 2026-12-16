// SPDX-License-Identifier: GPL-3.0-or-later
// P0-1's hostile samples (the checker's, J-5444): ordinary C# that csc takes and that grew the
// spike's translator past 2 GiB or 60 s; the budget refuses each with a KOKE7xxx first.
// An inlining fan-out of depth 26 (2^26 calls), pure int constants, no IR.
using System.Runtime.CompilerServices;
using Koke.Policy.Sdk.Simulations;

namespace Hostile;

[InlineArray(16)]
public struct Points
{
    Vec2 _e;
}

public struct S
{
    public Points P;
    public int A;
}

public sealed class FanOut : WindowSimulation<S>
{
    static int F0(int x) => F1(x) + F1(x + 1);
    static int F1(int x) => F2(x) + F2(x + 1);
    static int F2(int x) => F3(x) + F3(x + 1);
    static int F3(int x) => F4(x) + F4(x + 1);
    static int F4(int x) => F5(x) + F5(x + 1);
    static int F5(int x) => F6(x) + F6(x + 1);
    static int F6(int x) => F7(x) + F7(x + 1);
    static int F7(int x) => F8(x) + F8(x + 1);
    static int F8(int x) => F9(x) + F9(x + 1);
    static int F9(int x) => F10(x) + F10(x + 1);
    static int F10(int x) => F11(x) + F11(x + 1);
    static int F11(int x) => F12(x) + F12(x + 1);
    static int F12(int x) => F13(x) + F13(x + 1);
    static int F13(int x) => F14(x) + F14(x + 1);
    static int F14(int x) => F15(x) + F15(x + 1);
    static int F15(int x) => F16(x) + F16(x + 1);
    static int F16(int x) => F17(x) + F17(x + 1);
    static int F17(int x) => F18(x) + F18(x + 1);
    static int F18(int x) => F19(x) + F19(x + 1);
    static int F19(int x) => F20(x) + F20(x + 1);
    static int F20(int x) => F21(x) + F21(x + 1);
    static int F21(int x) => F22(x) + F22(x + 1);
    static int F22(int x) => F23(x) + F23(x + 1);
    static int F23(int x) => F24(x) + F24(x + 1);
    static int F24(int x) => F25(x) + F25(x + 1);
    static int F25(int x) => F26(x) + F26(x + 1);
    static int F26(int x) => x;
    protected override void Step(ref S s, in SimulationInput i)
    {
        int t = F0(1);
    }
}
