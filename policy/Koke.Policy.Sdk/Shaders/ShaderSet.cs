// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Shaders;

/// <summary>
/// The shaders of a policy (stage 4): those it declares (<see cref="PolicyBuilder.Shaders"/>) and
/// those its effects draw with, sent each time a session or generation opens, before the
/// declarations that name them: kokeWM forgets at each ResetDeclarations the shaders the
/// declarations do not name, and answers one it holds with nothing (<see cref="UiSession"/>
/// forgets its marks of the shaders sent at each opening, so a decoration's fills go again too,
/// and marks these sent for the generation). kokeWM's refusals of them are logged: its checks'
/// (<see cref="Event.ShaderRejected"/>) and the wire's (a refused form, a budget or an unknown
/// key; the host forgets the last two, so they are sent again).
/// </summary>
sealed class ShaderSet(PolicyContext context, IReadOnlyList<Shader> shaders)
{
    /// <summary>The kinds of events the shaders hear.</summary>
    public static readonly Type[] Heard = [typeof(Event.ShaderRejected), typeof(Event.DeclarationsRefused)];

    /// <summary>
    /// The most shaders a connection holds at once (DeclarationLimits.shaders at stage 4): kokeWM
    /// counts those its current declarations name, those sent since the reset before and those it
    /// is checking. Apart from it, kokeWM knows at most 1,024 keys a connection (refused ones
    /// included) and refuses a new key past them for its budget.
    /// </summary>
    public const int MaxShaders = 64;

    /// <summary>The shaders, in the order they are sent.</summary>
    public IReadOnlyList<Shader> Shaders => shaders;

    /// <summary>The commands a session or generation opens with: each shader, marked sent (the marks before forgotten).</summary>
    public IReadOnlyList<Command> Open(World world)
    {
        context.Ui.ForgetShaders();
        return [.. shaders.Where(s => context.Ui.ToSendShader(s.Key)).Select(s => new Command.DeclareShader(s))];
    }

    /// <summary>What <paramref name="e"/> tells of the shaders, logged.</summary>
    public void Handle(Changes changes, Event e)
    {
        switch (e)
        {
            case Event.ShaderRejected rejected:
                string first = rejected.Log.Split('\n', 2)[0];
                context.Log.WriteLine($"kokeWM rejected shader {Short(rejected.Key)} of the policy's ({rejected.Reason}): {first}");
                break;
            case Event.DeclarationsRefused refused:
                foreach (var r in refused.Declarations.Where(r => r.Kind == DeclarationKind.Shader))
                    context.Log.WriteLine($"kokeWM refused shader {(r.Shader is { } key ? Short(key) : "?")} of the policy's ({r.Reason?.ToString() ?? "?"}): {r.Detail}");
                break;
        }
    }

    static string Short(ShaderKey key) => key.ToString()[..12];
}
