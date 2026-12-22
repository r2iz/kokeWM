// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.AgentPanel.Tests;

public sealed class ContractTests
{
    [Fact]
    public void AConditionHoldsWhenEachOfItsTermsDoes()
    {
        var when = Given.Controls & !Given.Desktop;
        Assert.Equal([new Term(Fact.Controls, true), new Term(Fact.Desktop, false)], when.Terms);
        Assert.True(when.Holds([Fact.Controls]));
        Assert.False(when.Holds([Fact.Controls, Fact.Desktop]));
        Assert.False(when.Holds([]));
        Assert.True(When.Always.Holds([]));
        Assert.True(When.Always.Holds([Fact.Controls]));
    }

    [Fact]
    public void OnlyASingleFactIsNegated()
    {
        Assert.Equal(Given.Many, !!Given.Many);
        Assert.Throws<InvalidOperationException>(() => !(Given.Many & Given.Narrow));
        Assert.Throws<InvalidOperationException>(() => !When.Always);
    }

    [Fact]
    public void EveryFactCanBeGiven()
    {
        foreach (var fact in Enum.GetValues<Fact>())
        {
            var given = Assert.IsType<When>(typeof(Given).GetProperty(fact.ToString())?.GetValue(null));
            Assert.Equal([new Term(fact, true)], given.Terms);
        }
    }

    [Fact]
    public void AnExtentIsFixedOrLessThanTheSurface()
    {
        Assert.Equal(new Extent(false, 12), Extent.Of(12));
        Assert.Equal(new Extent(true, -48), Extent.FullLess(48));
        Assert.Equal(Extent.Whole, Extent.FullLess(0));
    }
}
