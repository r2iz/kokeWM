// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Policy.Tests;

/// <summary>
/// A window match is refused when it is made with a role kokeWM cannot read (J-4753's other
/// users, CP-M6-4's second run): kokeWM refuses the enum's 0 and a value it does not know as a
/// malformed message and skips the whole message, which for an animation rule or a decoration
/// is the opening's batch (its reset, bindings, decorations and cursors).
/// </summary>
public class WindowMatchTests
{
    sealed class Bare(WindowMatch match) : DecorationComponent(match)
    {
        protected override Node Build(DecorationState state) => new ClientArea();
    }

    [Fact]
    public void ARoleKokeWmWouldNotReadIsRefusedWhenTheMatchIsMade()
    {
        foreach (var role in new[] { WindowRole.Unspecified, (WindowRole)3 })
        {
            Assert.Throws<ArgumentException>(() => new WindowMatch { AppId = "foot", Roles = [WindowRole.Normal, role] });
            Assert.Throws<ArgumentException>(() => new PolicyBuilder().Animate(AnimationTrigger.Close, Transition.Fade(TimeSpan.FromMilliseconds(150)), new WindowMatch { Roles = [role] }));
            Assert.Throws<ArgumentException>(() => new Bare(new WindowMatch { Roles = [role] }));
        }
        var both = new WindowMatch { Roles = [WindowRole.Normal, WindowRole.Dialog] };
        Assert.Equal([WindowRole.Normal, WindowRole.Dialog], both.Roles);
    }

    [Fact]
    public void TheRolesAreTheMatchsOwnCopy()
    {
        List<WindowRole> roles = [WindowRole.Dialog];
        var match = new WindowMatch { Roles = roles };
        roles.Add(WindowRole.Unspecified);
        Assert.Equal([WindowRole.Dialog], match.Roles);
    }
}
