// SPDX-License-Identifier: MIT
using System.Text;

namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// What declarations hold of each kind kokeWM's whole budget counts (m6-plan 4.11; kokeWM's
/// limits.rs <c>UiCounts</c>): nodes, literal text in UTF-8 bytes, tracks, segments, cases,
/// bindings, and nodes with rich paint (a backdrop, a gradient or an image fill in any of their
/// styles). A window's own tree is not counted.
/// </summary>
sealed record DeclarationCounts
{
    public long Nodes { get; init; }

    public long Text { get; init; }

    public long Tracks { get; init; }

    public long Segments { get; init; }

    public long Cases { get; init; }

    public long Bindings { get; init; }

    public long AeroNodes { get; init; }

    public static DeclarationCounts operator +(DeclarationCounts a, DeclarationCounts b) => new()
    {
        Nodes = a.Nodes + b.Nodes,
        Text = a.Text + b.Text,
        Tracks = a.Tracks + b.Tracks,
        Segments = a.Segments + b.Segments,
        Cases = a.Cases + b.Cases,
        Bindings = a.Bindings + b.Bindings,
        AeroNodes = a.AeroNodes + b.AeroNodes,
    };

    /// <summary>What <paramref name="decoration"/>'s tree holds.</summary>
    public static DeclarationCounts Of(UiDecoration decoration)
    {
        long nodes = 0, text = 0, tracks = 0, segments = 0, cases = 0, bindings = 0, aero = 0;
        var pending = new Stack<UiNode>([decoration.Root]);
        while (pending.TryPop(out var node))
        {
            nodes++;
            if (node.Content is UiContent.Text { Value: UiText.Literal { Value: var literal } }) text += Encoding.UTF8.GetByteCount(literal);
            if (node.Motion is { } motion)
            {
                tracks += motion.Tracks.Count;
                segments += motion.Tracks.Sum(t => (long)t.Segments.Count);
            }
            cases += node.Cases.Count;
            bindings += node.Bindings.Count;
            if (IsAero(node.Style) || IsAero(node.Hover) || IsAero(node.Pressed) || node.Cases.Any(c => IsAero(c.Style))) aero++;
            foreach (var child in node.Children) pending.Push(child);
        }
        return new() { Nodes = nodes, Text = text, Tracks = tracks, Segments = segments, Cases = cases, Bindings = bindings, AeroNodes = aero };
    }

    static bool IsAero(UiStyle? style) => style is not null && (style.Backdrop is not null || style.Fill is UiFill.Gradient or UiFill.Image);
}

/// <summary>
/// kokeWM's whole budget of declarations, over every slot (m6-plan 4.11; kokeWM's limits.rs
/// <c>BUDGET</c>), which kokeWM refuses a batch past (<c>DeclarationsRefused { Budget }</c>).
/// </summary>
sealed record DeclarationBudget
{
    /// <summary>The plan's budget (its numbers are inferred, to be measured in U5).</summary>
    public static DeclarationBudget Plan { get; } = new();

    /// <summary>The most of each kind kokeWM takes.</summary>
    public DeclarationCounts Most { get; init; } = new()
    {
        Nodes = 32_768,
        Text = 1024 * 1024,
        Tracks = 16_384,
        Segments = 65_536,
        Cases = 65_536,
        Bindings = 16_384,
        AeroNodes = 4096,
    };

    /// <summary>The first of the budget <paramref name="counts"/> is past, in kokeWM's order (as "32768 nodes"); null: none.</summary>
    public string? Over(DeclarationCounts counts) =>
        counts.Nodes > Most.Nodes ? $"{Most.Nodes} nodes"
        : counts.Text > Most.Text ? $"{Most.Text} bytes of text"
        : counts.Tracks > Most.Tracks ? $"{Most.Tracks} tracks"
        : counts.Segments > Most.Segments ? $"{Most.Segments} segments"
        : counts.Cases > Most.Cases ? $"{Most.Cases} cases"
        : counts.Bindings > Most.Bindings ? $"{Most.Bindings} bindings"
        : counts.AeroNodes > Most.AeroNodes ? $"{Most.AeroNodes} nodes with rich paint"
        : null;
}
