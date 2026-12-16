// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry is a method of a generic type,
// which cannot be called as the host calls an entry.
using Koke.Policy.Sdk;

public static class GenericTypeEntry<T>
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder().Build();
}
