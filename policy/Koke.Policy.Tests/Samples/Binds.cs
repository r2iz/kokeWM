// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): binds Mod+1 and Mod+2 to callbacks and
// places every new window at (12, 34).
using Koke.Policy.Sdk;

public static class Binds
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder()
        .Place(Placement.At(12, 34))
        .Bind("Mod+1", c => c.Spawn("one"))
        .Bind("Mod+2", c => c.Spawn("two"))
        .Build();
}
