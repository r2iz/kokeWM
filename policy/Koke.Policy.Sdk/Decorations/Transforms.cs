// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// osu!framework's transform chain, for the motions that play in order on a node's trigger
/// (ADR-031 decisions 14, 36): each transform starts at the chain's time (0 at first) and goes
/// for its duration; <see cref="Delay"/> moves the time on, <see cref="Then"/> to the end of the
/// transforms so far, <see cref="Loop(int)"/> plays them all again. The SDK compiles a chain into
/// the node's tracks (<see cref="UiMotion"/>), which kokeWM plays on its own clock, over the
/// node's implicit animations; none moves the layout or the hits.
/// </summary>
/// <example><c>OnHover = t =&gt; t.ScaleTo(1.1, 120, Easing.OutQuint).Then().ScaleTo(1.0, 120)</c></example>
public sealed class Transforms
{
    const double MaxMilliseconds = 5000;
    const int MaxLoops = 16;

    readonly List<Step> _steps = [];
    double _time;
    uint? _loops;

    /// <summary>One transform: a property's value from a time, over a duration.</summary>
    internal readonly record struct Step(Kind Kind, double Start, double Duration, UiMotionValue Value, Curve? Curve);

    /// <summary>The drawn properties a track moves (one track a property).</summary>
    internal enum Kind
    {
        Offset,
        Scale,
        Rotation,
        Opacity,
        Tint,
    }

    /// <summary>The opacity, multiplied, to <paramref name="opacity"/> (0 to 1) in <paramref name="milliseconds"/>.</summary>
    public Transforms FadeTo(double opacity, double milliseconds = 0, Easing easing = Easing.None) =>
        Add(Kind.Opacity, new UiMotionValue.Opacity((float)opacity), milliseconds, easing);

    /// <summary>The offset, added, to (<paramref name="x"/>, <paramref name="y"/>) logical pixels.</summary>
    public Transforms MoveTo(double x, double y, double milliseconds = 0, Easing easing = Easing.None) =>
        Add(Kind.Offset, new UiMotionValue.Offset(new UiVec2((float)x, (float)y)), milliseconds, easing);

    /// <summary>The scale, multiplied, to <paramref name="scale"/> both ways.</summary>
    public Transforms ScaleTo(double scale, double milliseconds = 0, Easing easing = Easing.None) =>
        Add(Kind.Scale, new UiMotionValue.Scale(new UiVec2((float)scale, (float)scale)), milliseconds, easing);

    /// <summary>The scale, multiplied, to <paramref name="x"/> across and <paramref name="y"/> down.</summary>
    public Transforms ScaleTo(double x, double y, double milliseconds, Easing easing = Easing.None) =>
        Add(Kind.Scale, new UiMotionValue.Scale(new UiVec2((float)x, (float)y)), milliseconds, easing);

    /// <summary>The rotation, added, to <paramref name="degrees"/> clockwise.</summary>
    public Transforms RotateTo(double degrees, double milliseconds = 0, Easing easing = Easing.None) =>
        Add(Kind.Rotation, new UiMotionValue.Rotation((float)degrees), milliseconds, easing);

    /// <summary>The node and its children multiplied by <paramref name="tint"/>.</summary>
    public Transforms FadeColour(UiColor tint, double milliseconds = 0, Easing easing = Easing.None) =>
        Add(Kind.Tint, new UiMotionValue.Tint(tint), milliseconds, easing);

    /// <summary>The next transforms start <paramref name="milliseconds"/> later.</summary>
    public Transforms Delay(double milliseconds)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(milliseconds);
        _time += milliseconds;
        return this;
    }

    /// <summary>The next transforms start when every one so far has ended, <paramref name="delay"/> later.</summary>
    public Transforms Then(double delay = 0)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(delay);
        _time = _steps.Count == 0 ? _time : Math.Max(_time, _steps.Max(s => s.Start + s.Duration));
        _time += delay;
        return this;
    }

    /// <summary>All the transforms play <paramref name="times"/> times in all (1 to 16), each from the values the trigger found.</summary>
    public Transforms Loop(int times)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(times, 1);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(times, MaxLoops);
        _loops = (uint)times;
        return this;
    }

    /// <summary>A loop without end, which kokeWM never plays (its frames would never stop).</summary>
    /// <exception cref="DecorationException">Always: give <see cref="Loop(int)"/> a count.</exception>
    public Transforms Loop() =>
        throw new DecorationException($"a transform loop without a count never ends; give Loop its count (at most {MaxLoops})");

    Transforms Add(Kind kind, UiMotionValue value, double milliseconds, Easing easing)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(milliseconds);
        _steps.Add(new Step(kind, _time, Math.Round(milliseconds), value, Easings.Curve(easing)));
        return this;
    }

    /// <summary>The tracks of the chain on <paramref name="trigger"/>, one a property, in the order the properties first move.</summary>
    /// <exception cref="DecorationException">Two transforms of one property overlap, or a wait or a transform is longer than 5 s.</exception>
    internal IEnumerable<UiTrack> Tracks(UiTrigger trigger)
    {
        foreach (var steps in _steps.GroupBy(s => s.Kind))
        {
            List<UiSegment> segments = [];
            double end = 0;
            foreach (var step in steps.OrderBy(s => s.Start))
            {
                double start = Math.Round(step.Start);
                if (start < end)
                    throw new DecorationException($"two {step.Kind} transforms of one chain overlap (one starts at {start} ms, the one before ends at {end} ms)");
                double delay = start - end;
                if (delay > MaxMilliseconds || step.Duration > MaxMilliseconds)
                    throw new DecorationException($"a transform waits or takes at most {MaxMilliseconds} ms");
                segments.Add(new UiSegment(step.Value)
                {
                    Delay = TimeSpan.FromMilliseconds(delay),
                    Duration = TimeSpan.FromMilliseconds(step.Duration),
                    Curve = step.Curve,
                });
                end = start + step.Duration;
            }
            if (segments.Count > 32) throw new DecorationException("a track has at most 32 transforms");
            yield return new UiTrack(trigger, [.. segments]) { Repeat = _loops };
        }
    }
}
