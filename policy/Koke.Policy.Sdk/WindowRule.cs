// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// What a window rule does to the new windows it matches: each method sets one thing of how
/// the window starts, and what a rule leaves unset is up to the earlier rules and the policy's
/// defaults (see <see cref="PolicyBuilder.Rule"/>).
/// </summary>
public sealed class WindowRule
{
    internal Placement? ChosenPlacement { get; private set; }
    internal Size? ChosenSize { get; private set; }
    internal WindowState? ChosenState { get; private set; }
    internal DecorationMode? ChosenDecoration { get; private set; }
    internal bool? ChosenFocus { get; private set; }

    /// <summary>Places the window by <paramref name="placement"/> (where it applies).</summary>
    public WindowRule Place(Placement placement)
    {
        ChosenPlacement = placement;
        return this;
    }

    /// <summary>Gives the window <paramref name="width"/> × <paramref name="height"/> logical pixels instead of the size its client chooses.</summary>
    public WindowRule Size(double width, double height)
    {
        ChosenSize = new Size(width, height);
        return this;
    }

    /// <summary>Starts the window in <paramref name="state"/> instead of the state its client asked for.</summary>
    public WindowRule State(WindowState state)
    {
        ChosenState = state;
        return this;
    }

    /// <summary>Starts the window maximized.</summary>
    public WindowRule Maximized() => State(WindowState.Maximized);

    /// <summary>Starts the window fullscreen.</summary>
    public WindowRule Fullscreen() => State(WindowState.Fullscreen);

    /// <summary>Decorates the window by <paramref name="mode"/> (kokeWM follows the client's own wish first).</summary>
    public WindowRule Decoration(DecorationMode mode)
    {
        ChosenDecoration = mode;
        return this;
    }

    /// <summary>Whether the window takes the focus when it is shown.</summary>
    public WindowRule Focus(bool focus = true)
    {
        ChosenFocus = focus;
        return this;
    }

    /// <summary>Shows the window without the focus.</summary>
    public WindowRule NoFocus() => Focus(false);

    /// <summary>What <paramref name="later"/> sets, on top of what this rule sets.</summary>
    internal void Overlay(WindowRule later)
    {
        ChosenPlacement = later.ChosenPlacement ?? ChosenPlacement;
        ChosenSize = later.ChosenSize ?? ChosenSize;
        ChosenState = later.ChosenState ?? ChosenState;
        ChosenDecoration = later.ChosenDecoration ?? ChosenDecoration;
        ChosenFocus = later.ChosenFocus ?? ChosenFocus;
    }
}

/// <summary>
/// How new windows start: the policy's placement and the rules in order, every matching rule
/// on top of the earlier ones.
/// </summary>
sealed class WindowRules
{
    readonly List<(Func<NewWindow, bool> Match, WindowRule Rule)> _rules = [];

    /// <summary>Where a window goes when no rule's placement applies (FloatingPolicy's way).</summary>
    public Placement Placement { get; set; } = Placement.OverParent().Or(Placement.Cascade());

    public void Add(Func<NewWindow, bool> match, WindowRule rule) => _rules.Add((match, rule));

    /// <summary>
    /// How <paramref name="window"/> starts: at the rules' placement where it applies, else the
    /// policy's, else the origin; at the rules' size, else its client's; in the rules' state,
    /// else the one its client asked for (normal when it asked for none); with the focus and its
    /// own decorations unless the rules say otherwise.
    /// </summary>
    public Reply.Manage Decide(NewWindow window)
    {
        var effect = new WindowRule();
        foreach (var (match, rule) in _rules)
        {
            if (match(window)) effect.Overlay(rule);
        }
        var sized = window.WithSize(effect.ChosenSize);
        var (x, y) = effect.ChosenPlacement?.Where(sized) ?? Placement.Where(sized) ?? (0, 0);
        var requested = window.Hints.Requested;
        return new Reply.Manage(
            x,
            y,
            effect.ChosenSize,
            effect.ChosenState ?? (requested == WindowState.Unspecified ? WindowState.Normal : requested),
            effect.ChosenFocus ?? true,
            effect.ChosenDecoration ?? DecorationMode.Client);
    }
}
