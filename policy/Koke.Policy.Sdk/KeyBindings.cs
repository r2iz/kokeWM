// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// The policy's key bindings: each keys (kokeWM's binding spec, <c>Mod+Shift+Q</c>) to an action
/// kokeWM runs on the focused window itself, or to a callback kokeWM asks the policy to run, with
/// flags that make kokeWM repeat it or run it while the screen is locked or a client inhibits the
/// shortcuts. Callbacks are numbered from 1 in the order they are bound. kokeWM tells which
/// declarations it refused (<see cref="Event.BindingsRefused"/>).
/// </summary>
sealed class KeyBindings
{
    readonly List<BindingDecl> _declared = [];
    readonly List<Action<Changes>> _callbacks = [];

    /// <summary>Whether any keys are bound.</summary>
    public bool Any => _declared.Count > 0;

    /// <summary>Binds <paramref name="keys"/> to <paramref name="onFocused"/>, with <paramref name="flags"/> if any.</summary>
    /// <exception cref="ArgumentException">See <see cref="Declare"/>.</exception>
    /// <exception cref="ArgumentNullException">No action is given.</exception>
    public void Bind(string keys, WindowAction onFocused, BindingFlags? flags)
    {
        ArgumentNullException.ThrowIfNull(onFocused);
        Declare(keys, new BindingAction.OnFocused(onFocused), flags);
    }

    /// <summary>Binds <paramref name="keys"/> to <paramref name="callback"/>, with <paramref name="flags"/> if any.</summary>
    /// <exception cref="ArgumentException">See <see cref="Declare"/>.</exception>
    /// <exception cref="ArgumentNullException">No callback is given.</exception>
    public void Bind(string keys, Action<Changes> callback, BindingFlags? flags)
    {
        ArgumentNullException.ThrowIfNull(callback);
        Declare(keys, new BindingAction.Callback((uint)_callbacks.Count + 1), flags);
        _callbacks.Add(callback);
    }

    /// <summary>The command that declares the bindings to kokeWM, in place of the ones it has.</summary>
    public Command SetBindings() => new Command.SetBindings([.. _declared]);

    /// <summary>Runs callback <paramref name="callback"/> on <paramref name="changes"/>; nothing when no binding has it.</summary>
    public void Run(uint callback, Changes changes)
    {
        if (callback > 0 && callback <= _callbacks.Count) _callbacks[(int)callback - 1](changes);
    }

    /// <exception cref="ArgumentException">
    /// <paramref name="keys"/> is blank, or bound already (kokeWM refuses the whole declaration
    /// then); both after trimming, as kokeWM compares them.
    /// </exception>
    void Declare(string keys, BindingAction action, BindingFlags? flags)
    {
        string spec = keys.Trim();
        if (spec.Length == 0) throw new ArgumentException("no keys", nameof(keys));
        if (_declared.Any(d => d.Spec == spec)) throw new ArgumentException($"{spec} is bound already", nameof(keys));
        _declared.Add(new BindingDecl(spec, action, flags));
    }
}
