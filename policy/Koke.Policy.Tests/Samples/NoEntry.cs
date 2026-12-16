// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): compiles, but has no [PolicyEntry].
using Koke.Policy.Sdk;

public static class NoEntry
{
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder().Build();
}
