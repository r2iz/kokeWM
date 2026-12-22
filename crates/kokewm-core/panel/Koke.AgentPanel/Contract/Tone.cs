// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel;

/// <summary>An opaque color.</summary>
public abstract record Tone
{
    private Tone()
    {
    }

    /// <summary>Always the same.</summary>
    public sealed record Fixed(UiColor Color) : Tone;

    /// <summary>The one of <see cref="Palette"/> for the request or the grant; for several grants, that of the first of control.</summary>
    public sealed record Accent : Tone;

    /// <summary><paramref name="Part"/>, 0 to 1, of <paramref name="B"/> in <paramref name="A"/>, rounded to a color.</summary>
    public sealed record Mix(Tone A, Tone B, float Part) : Tone;
}
