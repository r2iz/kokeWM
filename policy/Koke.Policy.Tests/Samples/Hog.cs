// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): holds 400 MiB, more than a host may grow to.
using Koke.Policy.Sdk;

public static class Hog
{
    static byte[]? Held;

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        Held = new byte[400 << 20];
        for (int i = 0; i < Held.Length; i += 4096) Held[i] = 1;
        return new PolicyBuilder().Build();
    }
}
