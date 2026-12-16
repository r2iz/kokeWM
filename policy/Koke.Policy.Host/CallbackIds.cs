// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Policy.Host;

/// <summary>
/// A generation's binding callbacks as kokeWM sees them (m3-plan 3.29): the generation's number,
/// wrapping at 16 bits, in the upper 16 bits, and the policy's own number (from 1) in the lower.
/// The first generation of a host is number 0, so a host that never swaps sends the policy's
/// own numbers, as M2's did (FloatingPolicy's callbacks, the default policy's too).
/// A press that comes back for another generation (one sent just before a swap) is told apart
/// and answered with nothing, instead of running another callback of the new generation.
/// </summary>
static class CallbackIds
{
    /// <summary>The highest callback number a generation may declare.</summary>
    public const uint MaxCallback = 0xFFFF;

    /// <summary>Callback <paramref name="callback"/> of generation <paramref name="generation"/>, as sent to kokeWM.</summary>
    /// <exception cref="CallbackOverflowException">The policy declared more than <see cref="MaxCallback"/> callbacks.</exception>
    public static uint Tag(int generation, uint callback) =>
        callback <= MaxCallback
            ? ((uint)generation & 0xFFFF) << 16 | callback
            : throw new CallbackOverflowException(callback);

    /// <summary>The policy's own number of <paramref name="value"/>, when it is a callback of generation <paramref name="generation"/>.</summary>
    public static uint? Untag(int generation, uint value) =>
        value >> 16 == ((uint)generation & 0xFFFF) ? value & 0xFFFF : null;
}

/// <summary>A generation declared a callback number over <see cref="CallbackIds.MaxCallback"/>.</summary>
sealed class CallbackOverflowException(uint callback)
    : Exception($"the policy declares callback {callback}, over the {CallbackIds.MaxCallback} a generation may have");
