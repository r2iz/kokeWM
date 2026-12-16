// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using System.Net.Sockets;

namespace Koke.Policy.Host;

/// <summary>The connection kokeWM hands the host as an inherited descriptor.</summary>
static class InheritedSocket
{
    /// <summary>The descriptor named by <paramref name="value"/>, or null when it names none.</summary>
    public static int? ParseFd(string? value) =>
        int.TryParse(value, NumberStyles.None, CultureInfo.InvariantCulture, out int fd) ? fd : null;

    /// <summary>
    /// Owns the stream socket at <paramref name="fd"/>, marked close-on-exec first, so that a
    /// process the policy starts does not hold the connection open after the host is gone (.NET
    /// leaves an inherited descriptor inheritable). Throws <see cref="SocketException"/> when
    /// the descriptor is no stream socket.
    /// </summary>
    public static Socket Take(int fd)
    {
        Native.SetCloseOnExec(fd);
        var socket = new Socket(new SafeSocketHandle(fd, ownsHandle: true));
        if (socket.SocketType == SocketType.Stream) return socket;
        socket.Dispose();
        throw new SocketException((int)SocketError.SocketNotSupported);
    }
}
