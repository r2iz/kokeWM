// SPDX-License-Identifier: GPL-3.0-or-later
// A policy that decorates the windows of one app id itself and every other window with the
// default package's decoration, given last (m6-plan K6).
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

public sealed class Plain() : DecorationComponent(new WindowMatch { AppId = "plain" })
{
    protected override Node Build(DecorationState s) => new Column { Children = [new ClientArea { Grow = 1 }] };
}

public static class DecoratesWithTheDefaultPackage
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Decorate(new Plain(), new DefaultDecoration())
        .Build();
}
