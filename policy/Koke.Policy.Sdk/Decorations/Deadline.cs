// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// When work is to be done by, on a clock (m6-plan 4.11's precompute times): the precomputes of a
/// call or of an opening share one, and each slot's is the earlier of that one and its own length.
/// </summary>
sealed class Deadline
{
    readonly TimeProvider _clock;
    readonly long _began;

    Deadline(TimeProvider clock, long began, TimeSpan length) => (_clock, _began, Length) = (clock, began, length);

    /// <summary>The deadline <paramref name="length"/> from now on <paramref name="clock"/>.</summary>
    public static Deadline After(TimeProvider clock, TimeSpan length) => new(clock, clock.GetTimestamp(), length);

    /// <summary>The time it gave from its start.</summary>
    public TimeSpan Length { get; }

    /// <summary>Whether it is reached.</summary>
    public bool Passed => _clock.GetElapsedTime(_began) >= Length;

    /// <summary>The deadline <paramref name="length"/> from now, or what is left of this one when that ends first.</summary>
    public Deadline Within(TimeSpan length)
    {
        long now = _clock.GetTimestamp();
        var left = Length - _clock.GetElapsedTime(_began, now);
        return new(_clock, now, left >= length ? length : left > TimeSpan.Zero ? left : TimeSpan.Zero);
    }
}
