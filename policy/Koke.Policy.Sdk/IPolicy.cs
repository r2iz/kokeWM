// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;

[assembly: KokeSdkApi(8)]

namespace Koke.Policy.Sdk;

/// <summary>
/// A window-management policy: what kokeWM asks and tells, and what the policy answers (the
/// Rust contract's <c>Policy</c>). The host calls it for one message at a time, never
/// concurrently. <see cref="PolicyBuilder"/> builds one by method chaining.
/// </summary>
public interface IPolicy
{
    /// <summary>
    /// Answers <paramref name="request"/>, made with <paramref name="world"/> as it is now, with a
    /// reply of the request's kind and the commands decided along with it (see
    /// <see cref="Decision"/>). An answer that comes after the request's budget is dropped:
    /// kokeWM has applied its own (FloatingPolicy's). A taskbar's request goes to
    /// <see cref="DecideToplevel"/> instead.
    /// </summary>
    Decision Decide(World world, Request request);

    /// <summary>
    /// Learns of <paramref name="e"/>, which <paramref name="world"/> already shows, and returns
    /// the commands it wants applied.
    /// </summary>
    IReadOnlyList<Command> Notify(World world, Event e);

    /// <summary>
    /// kokeWM accepted the session: returns the commands to send before anything else, such as
    /// the policy's key bindings (<see cref="Command.SetBindings"/>; until then kokeWM keeps the
    /// bindings it has). The whole world comes next. None by default.
    /// </summary>
    IReadOnlyList<Command> Connected() => [];

    /// <summary>
    /// As <see cref="Connected()"/>, with the world kokeWM sent with its welcome: what a policy
    /// declares that the world decides (its groups for the monitors there, say). From stage 2 of
    /// the contract, the host sends them after a reset of kokeWM's declarations, in one batch, on
    /// every connection and every new generation. By default, <see cref="Connected()"/>'s.
    /// </summary>
    IReadOnlyList<Command> Connected(World world) => Connected();

    /// <summary>
    /// Answers a taskbar's <paramref name="request"/> (stage 3), made with <paramref name="world"/>
    /// as it is now, with <see cref="Reply.Allow"/> and the commands decided along with it, as
    /// <see cref="Decide"/> answers an activation: kokeWM does what the taskbar asks only when it is
    /// allowed, after the commands along. A policy that denies one can do it its own way along
    /// (minimize the window with its own transition, say). kokeWM finishes an allowed restore of a
    /// minimized window (<see cref="ToplevelAction.SetMinimized"/> false) as an activate: restored,
    /// shown, its group shown, raised and focused (a window no longer mapped is only restored). By
    /// default, every request is allowed.
    /// </summary>
    Decision DecideToplevel(World world, Request.Toplevel request) => new(new Reply.Allow(true));
}

/// <summary>What the host tells a policy it builds (<see cref="PolicyEntryAttribute"/>).</summary>
public sealed class PolicyContext
{
    /// <summary>
    /// The stage of the policy contract kokeWM chose for the session (ADR-022): 1 is the contract
    /// of M2, 2 of M4, 3 of M6 (the UI tree and the taskbars' requests), 4 of M7 (the policy's
    /// effects), 5 of M8 (text shadows, live cursors, the overview's sends, the window under the
    /// pointer), 6 (cursor warps and tiled edges), 7 (modal dialogs, the clients' toplevel tags
    /// and the bell) and 8 (overlays shown for a moment, and the user's messages). Higher stages bring more to declare, which the SDK sends only when kokeWM
    /// chose them.
    /// </summary>
    public uint ProtocolVersion { get; init; } = 1;

    /// <summary>Where the policy writes what goes into kokeWM's log (the host's standard error).</summary>
    public TextWriter Log { get; init; } = Console.Error;

    /// <summary>
    /// What the connection holds of the policy's UI across generations (stage 3): the host gives
    /// every generation of a connection the same, so that a hot reload neither reuses a revision
    /// nor sends an image again that kokeWM holds.
    /// </summary>
    public UiSession Ui { get; init; } = new();

    /// <summary>
    /// kokeWM's default package as the host ships it (stage 4; m7-plan 4.2): a
    /// <see cref="PolicyBuilder"/> declares its effects on a connection of stage 4 after the
    /// policy's own, unless the policy opts out (<see cref="PolicyBuilder.WithoutDefaultPackage"/>).
    /// Null: none (a policy built without the host's context).
    /// </summary>
    public IDefaultPackage? DefaultPackage { get; init; }
}

/// <summary>
/// What kokeWM ships beside the SDK as its default package (m7-plan 4.2, 12.16): the built-in
/// effects written with the SDK, each of the default package's mark and standing for the built-in
/// it replaces, the wobbly windows' simulation with its rule, and the overview modes. The host gives it in
/// <see cref="PolicyContext.DefaultPackage"/>; the SDK holds none of its own
/// (<c>Koke.Policy.Defaults</c> has kokeWM's).
/// </summary>
public interface IDefaultPackage
{
    /// <summary>Its effects, in the order of their ids after the policy's own: new ones each time.</summary>
    IReadOnlyList<Effects.WindowEffect> Effects();

    /// <summary>
    /// Its simulation rules, after the policy's own (the simulations they name declared after the
    /// policy's): new ones each time. None by default.
    /// </summary>
    IReadOnlyList<Simulations.SimulationRule> SimulationRules() => [];

    /// <summary>
    /// Its overview modes, declared after the policy's own (ids after theirs), but for those whose
    /// frame program is of a type the policy's modes have themselves: new ones each time. None by
    /// default.
    /// </summary>
    IReadOnlyList<Overview.OverviewMode> OverviewModes() => [];
}

/// <summary>
/// Marks the method the host calls to build the policy of a source:
/// <c>[PolicyEntry] public static IPolicy Create(PolicyContext context)</c>, one in a source.
/// The host calls it again for every generation (each time the source is saved and compiles).
/// </summary>
[AttributeUsage(AttributeTargets.Method, AllowMultiple = false, Inherited = false)]
public sealed class PolicyEntryAttribute : Attribute
{
}

/// <summary>
/// The version of the SDK's public API (m3-plan 3.39), which goes up when that API gains
/// something; nothing is taken away from it (an old name stays, marked obsolete). It is counted
/// apart from the contract's stages (<see cref="PolicyContext.ProtocolVersion"/>).
/// </summary>
[AttributeUsage(AttributeTargets.Assembly, AllowMultiple = false)]
public sealed class KokeSdkApiAttribute(int version) : Attribute
{
    /// <summary>The version.</summary>
    public int Version { get; } = version;
}
