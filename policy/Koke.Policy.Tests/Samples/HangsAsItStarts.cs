// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry never returns.
using Koke.Policy.Sdk;

public static class HangsAsItStarts
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        Thread.Sleep(Timeout.Infinite);
        throw new InvalidOperationException("never");
    }
}
