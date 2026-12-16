// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry is a generic method, which
// cannot be called as the host calls an entry.
using Koke.Policy.Sdk;

public static class GenericEntry
{
    [PolicyEntry]
    public static IPolicy Create<T>(PolicyContext context) => new PolicyBuilder().Build();
}
