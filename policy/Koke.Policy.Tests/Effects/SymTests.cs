// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>An effect made of a lambda, for the tests.</summary>
sealed class Lambda(EffectKinds kinds, Func<EffectContext, EffectSpec> build) : WindowEffect(kinds)
{
    public Lambda(Func<EffectContext, EffectSpec> build)
        : this(EffectKinds.Open, build)
    {
    }

    protected override EffectSpec Build(EffectContext e) => build(e);
}

/// <summary>
/// What cannot be captured symbolically is refused clearly where C# would read a symbolic value as
/// a C# one at run time (m7-plan 4.2, J-5480): its equality, hash and text throw, and a value
/// lives only in the Build that made it.
/// </summary>
public class SymTests
{
    static EffectException Refused(Func<EffectContext, EffectSpec> build) =>
        Assert.Throws<EffectException>(() => EffectDeclaration.Of(new Lambda(build)));

    [Fact]
    public void EqualityHashAndTextOfASymbolicValueThrow()
    {
        Assert.Contains("Equals would read a symbolic value", Refused(e => e.Time.Equals(e.Time) ? new() : new()).Message);
        Assert.Contains("GetHashCode", Refused(e => new Dictionary<Sym, int> { [e.Time] = 1 }.Count > 0 ? new() : new()).Message);
        Assert.Contains("ToString", Refused(e => $"{e.Time}".Length > 0 ? new() : new()).Message);
        Assert.Contains("ToString", Refused(e => e.Showing.ToString().Length > 0 ? new() : new()).Message);
        Assert.Contains("Equals", Refused(e => e.Rest.Equals(e.Old) ? new() : new()).Message);
        Assert.Contains("GetHashCode", Refused(e => e.Origin.GetHashCode() > 0 ? new() : new()).Message);
    }

    [Fact]
    public void ASymbolicValueExistsOnlyWhileABuildRuns()
    {
        Assert.Contains("only while an effect's Build runs", Assert.Throws<EffectException>(() => { Sym s = 1.0; _ = s; }).Message);
        Assert.Contains("only while an effect's Build runs", Assert.Throws<EffectException>(() => Config.Number("effects.cube.zoom")).Message);
        EffectContext? kept = null;
        EffectDeclaration.Of(new Lambda(e =>
        {
            kept = e;
            return new();
        }));
        Assert.Contains("read only while its Build runs", Assert.Throws<EffectException>(() => kept!.Rest).Message);
    }

    [Fact]
    public void AValueOfAnotherBuildIsRefused()
    {
        Sym? earlier = null;
        var refused = Refused(e =>
        {
            var spec = new EffectSpec { Opacity = earlier ?? e.Time };
            earlier = e.Time;
            return spec;
        });
        Assert.Contains("of another Build", refused.Message);
        Assert.Contains("no Build made", Refused(e => new() { Opacity = default(Sym) + 1.0 }).Message);
    }
}
