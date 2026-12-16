// SPDX-License-Identifier: MIT
using System.Buffers.Binary;
using System.Security.Cryptography;
using System.Text;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Policy.Sdk;

/// <summary>
/// An image a decoration shows (stage 3; m6-stage3-freeze 1.3): premultiplied RGBA8 pixels for an
/// output scale, and the key kokeWM knows it by. The SDK sends it to kokeWM once a connection,
/// before the first declaration that names it (<see cref="Command.DeclareImage"/>), and again
/// when kokeWM evicted it or did not hold it.
/// </summary>
public sealed class UiImage
{
    const string KeyPrefix = "kokewm-image-v1";

    readonly byte[] _rgba;

    /// <summary>
    /// An image of <paramref name="width"/> × <paramref name="height"/> pixels (1 to 256 each) for
    /// an output scale of <paramref name="scale120"/> 120ths (120 to 480), its pixels
    /// <paramref name="rgba"/>: premultiplied RGBA8, rows top to bottom, width × height × 4 bytes.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">A size or the scale is out of its range.</exception>
    /// <exception cref="ArgumentException">The pixels are not width × height × 4 bytes.</exception>
    public UiImage(uint width, uint height, uint scale120, ReadOnlySpan<byte> rgba)
    {
        ArgumentOutOfRangeException.ThrowIfZero(width);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(width, 256u);
        ArgumentOutOfRangeException.ThrowIfZero(height);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(height, 256u);
        ArgumentOutOfRangeException.ThrowIfLessThan(scale120, 120u);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(scale120, 480u);
        if (rgba.Length != width * height * 4)
            throw new ArgumentException($"{width}x{height} pixels are {width * height * 4} bytes, not {rgba.Length}", nameof(rgba));
        (Width, Height, Scale120, _rgba) = (width, height, scale120, rgba.ToArray());
        Key = KeyOf(width, height, scale120, _rgba);
    }

    /// <summary>Its width in pixels.</summary>
    public uint Width { get; }

    /// <summary>Its height in pixels.</summary>
    public uint Height { get; }

    /// <summary>The output scale its pixels are for, in 120ths.</summary>
    public uint Scale120 { get; }

    /// <summary>Its pixels.</summary>
    public ReadOnlyMemory<byte> Rgba => _rgba;

    /// <summary>Its key: SHA-256 of <c>"kokewm-image-v1"</c>, the width, the height and the scale (each a little-endian u32), then the pixels.</summary>
    public UiImageKey Key { get; }

    /// <summary>
    /// A fill of this image (<see cref="UiFill.Image"/>), pinned to <paramref name="anchor"/>,
    /// filling as <paramref name="fit"/> says, at <paramref name="opacity"/>. Made in a
    /// decoration's <c>Build</c>, the SDK sends the image with the declaration.
    /// </summary>
    public UiFill.Image Fill(UiAnchor? anchor = null, UiFit? fit = null, float? opacity = null)
    {
        Evaluation.Current?.Uses(this);
        return new UiFill.Image(Key) { Anchor = anchor, Fit = fit, Opacity = opacity };
    }

    static UiImageKey KeyOf(uint width, uint height, uint scale120, byte[] rgba)
    {
        using var sha = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
        sha.AppendData(Encoding.ASCII.GetBytes(KeyPrefix));
        Span<byte> word = stackalloc byte[4];
        foreach (uint value in (ReadOnlySpan<uint>)[width, height, scale120])
        {
            BinaryPrimitives.WriteUInt32LittleEndian(word, value);
            sha.AppendData(word);
        }
        sha.AppendData(rgba);
        return new UiImageKey([.. sha.GetHashAndReset()]);
    }
}

/// <summary>
/// What a connection to kokeWM holds of the policy's UI across its generations (stage 3): the
/// revisions given to declarations, the images sent (m6-plan 4.10), the shaders sent (stage 4) and
/// the most nodes kokeWM takes in a slot. The host makes one a connection (<see cref="PolicyContext.Ui"/>), and holds each call
/// of the policy in an emission that holds only when it sends the call's commands.
/// </summary>
public sealed class UiSession
{
    readonly HashSet<UiImageKey> _sent = [];
    uint _revision;

    /// <summary>A connection whose slots take at most <paramref name="nodeLimit"/> nodes each.</summary>
    public UiSession(uint nodeLimit = DefaultNodeLimit)
    {
        NodeLimit = nodeLimit;
    }

    /// <summary>The nodes of a slot kokeWM takes when its handshake says no other (m6-plan 4.3).</summary>
    public const uint DefaultNodeLimit = 4096;

    /// <summary>The most nodes kokeWM takes in one slot's tree.</summary>
    public uint NodeLimit { get; }

    /// <summary>A revision no declaration of this connection had (never 0).</summary>
    internal uint NextRevision()
    {
        if (++_revision == 0) _revision = 1;
        return _revision;
    }

    /// <summary>
    /// Whether <paramref name="key"/> is to be sent: not sent yet, or evicted since. It is marked
    /// sent either way (until the emission is undone, when one is open).
    /// </summary>
    internal bool ToSend(UiImageKey key)
    {
        if (!_sent.Add(key)) return false;
        Undoable(() => _sent.Remove(key));
        return true;
    }

    /// <summary>kokeWM no longer holds <paramref name="key"/>: it is sent again before its next use.</summary>
    internal void Forget(UiImageKey key) => _sent.Remove(key);

    readonly HashSet<Shaders.ShaderKey> _shadersSent = [];

    /// <summary>
    /// Whether the shader of <paramref name="key"/> is to be sent (stage 4): not sent on this
    /// connection yet, or forgotten since. It is marked sent either way (until the emission is
    /// undone, when one is open).
    /// </summary>
    internal bool ToSendShader(Shaders.ShaderKey key)
    {
        if (!_shadersSent.Add(key)) return false;
        Undoable(() => _shadersSent.Remove(key));
        return true;
    }

    /// <summary>kokeWM did not take the shader of <paramref name="key"/> for now (an unknown key, its budget): it is sent again with the next declarations.</summary>
    internal void ForgetShader(Shaders.ShaderKey key) => _shadersSent.Remove(key);

    /// <summary>
    /// A session or generation opens: kokeWM forgets at its ResetDeclarations the shaders its
    /// declarations do not name (the final freeze's A2), so every shader is sent again before its
    /// next use, a window's patch's fill among them (kokeWM does not refuse that patch's unknown key).
    /// </summary>
    internal void ForgetShaders() => _shadersSent.Clear();

    // What undoes the changes of the emission the host holds open, last first; null: none is
    // open, and a change holds at once.
    List<Action>? _undo;

    /// <summary>
    /// The host begins a call of the policy whose commands it may not send (they come past the
    /// contract's frame, or the call throws): what the SDK sets in it of what kokeWM holds (the
    /// images sent, the slots' declarations, revisions and windows' trees) is undone unless
    /// <see cref="Commit"/> comes first. An emission begun before and not committed is undone now.
    /// Without an emission (a policy called by no host), every change holds at once.
    /// </summary>
    internal void BeginEmission()
    {
        if (_undo is { } undo)
        {
            _undo = null;
            for (int i = undo.Count - 1; i >= 0; i--) undo[i]();
        }
        _undo = [];
    }

    /// <summary>The host sends the emission's commands: what it set holds.</summary>
    internal void Commit() => _undo = null;

    /// <summary>The emission that is open (null: none), which a holder of what kokeWM holds marks once.</summary>
    internal object? Emission => _undo;

    /// <summary><paramref name="undo"/> undoes a change of the emission that is open, if one is.</summary>
    internal void Undoable(Action undo) => _undo?.Add(undo);
}
