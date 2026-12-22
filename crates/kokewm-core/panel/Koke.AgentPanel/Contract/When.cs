// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel;

/// <summary>What kokeWM tells about what is shown. Inside <see cref="Each"/> it is about that grant.</summary>
public enum Fact
{
    /// <summary>It is about control, not viewing.</summary>
    Controls,
    /// <summary>It is about the whole desktop, not a window.</summary>
    Desktop,
    /// <summary>The agent has a pointer and a keyboard of its own.</summary>
    SeparateSeat,
    /// <summary>Allowing the request ends a grant.</summary>
    Conflict,
    /// <summary>The same agent has the other access (viewing for control) to all the request is about.</summary>
    OtherWhole,
    /// <summary>The same agent has the other access to a part of the desktop asked for.</summary>
    OtherPart,
    /// <summary>Allowing the request ends this grant.</summary>
    Ends,
    /// <summary>More than one grant is in effect.</summary>
    Many,
    /// <summary>A grant in effect is of control.</summary>
    AnyControls,
    /// <summary>A grant in effect is of viewing.</summary>
    AnyViews,
    /// <summary>
    /// The surface is narrower than <see cref="PanelDefinition.MaxWidth"/>, or a badge with a
    /// name than <see cref="PanelDefinition.NamedBadgeWidth"/>.
    /// </summary>
    Narrow,
    /// <summary>The texts are in Japanese.</summary>
    Japanese,
    /// <summary>The agent gave itself a name.</summary>
    Named,
}

/// <summary>That <paramref name="Fact"/> is so, or is not.</summary>
public readonly record struct Term(Fact Fact, bool Holds);

/// <summary>Holds when each of <paramref name="Terms"/> does. <see cref="Given"/> has each fact.</summary>
public sealed record When(UiList<Term> Terms)
{
    /// <summary>Holds whatever the facts are.</summary>
    public static When Always { get; } = new([]);

    /// <summary>Both hold.</summary>
    public static When operator &(When a, When b) => new([.. a.Terms, .. b.Terms]);

    /// <summary>The one fact of <paramref name="when"/> the other way around.</summary>
    /// <exception cref="InvalidOperationException">It has not exactly one fact.</exception>
    public static When operator !(When when) => when.Terms is [var term]
        ? new([term with { Holds = !term.Holds }])
        : throw new InvalidOperationException("only a single fact is negated");

    /// <summary>Whether it holds while <paramref name="facts"/>, and no others, are so.</summary>
    public bool Holds(IReadOnlyCollection<Fact> facts) => Terms.All(t => facts.Contains(t.Fact) == t.Holds);
}

/// <summary>Each fact as a condition.</summary>
public static class Given
{
    /// <inheritdoc cref="Fact.Controls"/>
    public static When Controls { get; } = Of(Fact.Controls);

    /// <inheritdoc cref="Fact.Desktop"/>
    public static When Desktop { get; } = Of(Fact.Desktop);

    /// <inheritdoc cref="Fact.SeparateSeat"/>
    public static When SeparateSeat { get; } = Of(Fact.SeparateSeat);

    /// <inheritdoc cref="Fact.Conflict"/>
    public static When Conflict { get; } = Of(Fact.Conflict);

    /// <inheritdoc cref="Fact.OtherWhole"/>
    public static When OtherWhole { get; } = Of(Fact.OtherWhole);

    /// <inheritdoc cref="Fact.OtherPart"/>
    public static When OtherPart { get; } = Of(Fact.OtherPart);

    /// <inheritdoc cref="Fact.Ends"/>
    public static When Ends { get; } = Of(Fact.Ends);

    /// <inheritdoc cref="Fact.Many"/>
    public static When Many { get; } = Of(Fact.Many);

    /// <inheritdoc cref="Fact.AnyControls"/>
    public static When AnyControls { get; } = Of(Fact.AnyControls);

    /// <inheritdoc cref="Fact.AnyViews"/>
    public static When AnyViews { get; } = Of(Fact.AnyViews);

    /// <inheritdoc cref="Fact.Narrow"/>
    public static When Narrow { get; } = Of(Fact.Narrow);

    /// <inheritdoc cref="Fact.Japanese"/>
    public static When Japanese { get; } = Of(Fact.Japanese);

    /// <inheritdoc cref="Fact.Named"/>
    public static When Named { get; } = Of(Fact.Named);

    private static When Of(Fact fact) => new([new Term(fact, true)]);
}
