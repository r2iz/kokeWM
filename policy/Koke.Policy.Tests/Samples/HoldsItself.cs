// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): hands the runtime a handler of its own
// as it is built, which holds its generation after the host lets it go.
using Koke.Policy.Sdk;

public static class HoldsItself
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        AppDomain.CurrentDomain.ProcessExit += (_, _) => { };
        return new PolicyBuilder().Build();
    }
}
