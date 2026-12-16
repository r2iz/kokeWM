// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests) written against the SDK's API 2: an
// IPolicy of its own, which knows the requests of stage 2 and throws on any other.
using Koke.Policy.Sdk;

public static class Api2Policy
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new Policy();

    sealed class Policy : IPolicy
    {
        public Decision Decide(World world, Request request) => request switch
        {
            Request.Manage => new(new Reply.Manage(1, 2, null, WindowState.Normal, true, DecorationMode.Client)),
            Request.Activate => new(new Reply.Allow(false)),
            Request.Binding => new(new Reply.Run([])),
            Request.ActivateGroup => new(new Reply.ActivateGroup(true)),
            _ => throw new ArgumentOutOfRangeException(nameof(request), request, "a request of API 2 only"),
        };

        public IReadOnlyList<Command> Notify(World world, Event e) => [];
    }
}
