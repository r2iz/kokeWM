// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Tests;

/// <summary>What a declared part shows while <paramref name="facts"/> hold, as the compositor reads the contract.</summary>
internal sealed class Shown
{
    private readonly HashSet<Fact> _facts;

    public Shown(Part part, IEnumerable<Fact> facts)
    {
        _facts = [.. facts];
        Add(part);
    }

    public List<Part> Parts { get; } = [];

    public IEnumerable<Button> Buttons => Parts.OfType<Button>();

    public IEnumerable<Label> Labels => Parts.OfType<Label>();

    /// <summary>The texts, labels and buttons, in order.</summary>
    public IEnumerable<Say> Says => Parts.Select(p => p switch
    {
        Label label => label.Text,
        Button button => button.Text,
        _ => null,
    }).OfType<Say>();

    public IEnumerable<string> English => Says.OfType<Say.Words>().Select(w => w.En);

    private void Add(Part part)
    {
        if (part is not (Choose or Each))
        {
            Parts.Add(part);
        }

        foreach (var child in Under(part))
        {
            Add(child);
        }
    }

    private IEnumerable<Part> Under(Part part) => part switch
    {
        Box box => box.Children,
        Each each => [each.Child],
        Choose choose => choose.Cases.FirstOrDefault(c => c.When.Holds(_facts))?.Children ?? [],
        _ => [],
    };

    /// <summary>Every part, shown or not.</summary>
    public static IEnumerable<Part> All(Part part) => part switch
    {
        Box box => box.Children.SelectMany(All).Prepend(part),
        Each each => All(each.Child).Prepend(part),
        Choose choose => choose.Cases.SelectMany(c => c.Children).SelectMany(All).Prepend(part),
        _ => [part],
    };

    /// <summary>Every set of <paramref name="facts"/>.</summary>
    public static IEnumerable<Fact[]> Sets(params Fact[] facts) =>
        Enumerable.Range(0, 1 << facts.Length).Select(set => facts.Where((_, i) => (set & (1 << i)) != 0).ToArray());

    /// <summary>A tone's color, mixed as `theme::mix` does.</summary>
    public static uint Rgba(Tone tone, UiColor accent) => tone switch
    {
        Tone.Fixed(var color) => color.Rgba,
        Tone.Accent => accent.Rgba,
        Tone.Mix(var a, var b, var part) => Mix(Rgba(a, accent), Rgba(b, accent), part),
        _ => throw new ArgumentOutOfRangeException(nameof(tone)),
    };

    private static uint Mix(uint a, uint b, float part)
    {
        uint mixed = 0xFF;
        foreach (var shift in (int[])[8, 16, 24])
        {
            float from = (a >> shift) & 0xFF, to = (b >> shift) & 0xFF;
            mixed |= (uint)MathF.Round(from + ((to - from) * part), MidpointRounding.AwayFromZero) << shift;
        }

        return mixed;
    }

    /// <summary>WCAG's contrast ratio of two opaque colors.</summary>
    public static double Contrast(uint a, uint b)
    {
        var (x, y) = (Luminance(a), Luminance(b));
        return (Math.Max(x, y) + 0.05) / (Math.Min(x, y) + 0.05);
    }

    private static double Luminance(uint rgba)
    {
        double Channel(int shift)
        {
            var c = ((rgba >> shift) & 0xFF) / 255.0;
            return c <= 0.04045 ? c / 12.92 : Math.Pow((c + 0.055) / 1.055, 2.4);
        }

        return (0.2126 * Channel(24)) + (0.7152 * Channel(16)) + (0.0722 * Channel(8));
    }
}
