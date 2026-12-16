// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>Identifies an effect the policy declares (stage 4): <see cref="PolicyBuilder.Effects"/> numbers them 1 on, in their order.</summary>
public readonly record struct EffectId(uint Value);
