using System.Net.Sockets;
using System.Runtime.InteropServices;

namespace Koke.Policy.Host;

/// <summary>The two socket calls .NET does not expose.</summary>
static class Native
{
    const int AF_UNIX = 1, SOCK_STREAM = 1, SOCK_CLOEXEC = 0x80000;
    const int F_GETFD = 1, F_SETFD = 2, FD_CLOEXEC = 1;

    [DllImport("libc", SetLastError = true)]
    static extern int socketpair(int domain, int type, int protocol, int[] sv);

    [DllImport("libc", SetLastError = true)]
    static extern int fcntl(int fd, int cmd, int arg);

    /// <summary>A connected pair of Unix stream sockets, close-on-exec.</summary>
    public static (Socket, Socket) SocketPair()
    {
        var sv = new int[2];
        if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, sv) != 0)
            throw new SocketException(Marshal.GetLastPInvokeError());
        return (new Socket(new SafeSocketHandle(sv[0], true)), new Socket(new SafeSocketHandle(sv[1], true)));
    }

    /// <summary>Marks an inherited descriptor close-on-exec, so that children of the host do not keep it open.</summary>
    public static void SetCloseOnExec(int fd)
    {
        int flags = fcntl(fd, F_GETFD, 0);
        if (flags < 0 || fcntl(fd, F_SETFD, flags | FD_CLOEXEC) < 0)
            throw new SocketException(Marshal.GetLastPInvokeError());
    }
}
