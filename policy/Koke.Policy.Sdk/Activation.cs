// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// Who may activate a window (xdg-activation): rules for <see cref="PolicyBuilder.AllowActivation"/>,
/// <see cref="FromFocused"/> (the default), <see cref="FromFocusedOrClicked"/> and <see cref="Always"/>.
/// </summary>
public static class Activation
{
    /// <summary>
    /// A client that held the keyboard when it asked, or the user's own pick in an overview or a
    /// switcher (FloatingPolicy's rule, and the default).
    /// </summary>
    public static bool FromFocused(World world, Request.Activate request) => request.Source switch
    {
        ActivationSource.Overview or ActivationSource.Switcher => true,
        _ => request.Token.FromFocused,
    };

    /// <summary>
    /// As <see cref="FromFocused"/>, and also a client whose token was made with the click the user
    /// just made on it (<see cref="ActivationToken.FromPress"/>, stage 5): a notification or a panel
    /// the user just clicked hands the focus on to the window it opens. The press is fixed when the
    /// token is made, and a token works for 30 s from its making, more than once, and outlives the
    /// surface it was asked for: so a token made at the click lets whoever holds it (the clicked
    /// client, or any application it hands the token to) take the focus for its windows, any number
    /// of times, for those 30 s, also after later clicks or typing (only kokeWM's 1 s hold while the
    /// user types applies); a request made within them for a window that has not mapped yet, or while
    /// the session is locked, is decided later, when the window maps or the session is unlocked, with
    /// the same token. It equals <see cref="FromFocused"/> whenever kokeWM does not tell the
    /// press: in a session below stage 5, or with a kokeWM older than this rule.
    /// </summary>
    public static bool FromFocusedOrClicked(World world, Request.Activate request) =>
        FromFocused(world, request) || request.Token.FromPress;

    /// <summary>Every client.</summary>
    public static bool Always(World world, Request.Activate request) => true;
}
