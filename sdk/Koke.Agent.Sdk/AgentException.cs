// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Agent;

/// <summary>Why an operation failed.</summary>
public enum AgentErrorCode
{
    /// <summary>A code this SDK does not know: see <see cref="AgentException.ServerCode"/>.</summary>
    Unknown,

    /// <summary>The request is malformed or past a limit of its fields.</summary>
    InvalidRequest,

    /// <summary>This kokeWM does not have the operation, or not the protocol.</summary>
    Unsupported,

    /// <summary>Another request or operation is under way.</summary>
    Busy,

    /// <summary>The session is locked.</summary>
    Locked,

    /// <summary>The grant is over: see <see cref="AgentException.EndReason"/>.</summary>
    InactiveGrant,

    /// <summary>No active grant allows this. Screen access and control are separate grants.</summary>
    AccessNotGranted,

    /// <summary>The target does not exist or cannot be delegated.</summary>
    TargetUnavailable,

    /// <summary>The target is not shown at the moment.</summary>
    TargetHidden,

    /// <summary>An authentication window is open, even if hidden, so that the desktop is not captured.</summary>
    ProtectedContent,

    /// <summary>What was seen at the point is no longer there. Nothing was sent.</summary>
    StaleObservation,

    /// <summary>The point is not in the target.</summary>
    OutsideTarget,

    /// <summary>A key or a button is held, which the operation does not allow.</summary>
    InputHeld,

    /// <summary>A limit of kokeWM is reached.</summary>
    Limit,

    /// <summary>The image could not be made.</summary>
    CaptureFailed,

    /// <summary>The display cannot tell that the user has been shown the grant.</summary>
    PresentationUnavailable,

    /// <summary>No connection could be made. No other address is tried.</summary>
    ConnectionFailed,

    /// <summary>The connection is over, and every grant of it.</summary>
    ConnectionClosed,

    /// <summary>The connection reached another environment than the endpoint names.</summary>
    EnvironmentMismatch,

    /// <summary>The request ended before it was granted: see <see cref="AgentException.EndReason"/>.
    /// Do not simply ask again.</summary>
    RequestEnded,

    /// <summary>The connection was lost before the reply: the action may have been done.</summary>
    OutcomeUnknown,

    /// <summary>A reply is not one of the protocol.</summary>
    ProtocolError,

    /// <summary>No such dedicated session.</summary>
    NotFound,

    /// <summary>The dedicated session could not be started.</summary>
    StartFailed,

    /// <summary>The app could not be started in the dedicated session.</summary>
    LaunchFailed,

    /// <summary>The app cannot use the separate seat that was asked for, nor was the user's to be had
    /// in its place.</summary>
    SeatUnsupported,
}

/// <summary>A failed operation. The SDK never repeats one by itself.</summary>
public sealed class AgentException : Exception
{
    internal AgentException(
        AgentErrorCode code, string message, Exception? inner = null, string? serverCode = null, GrantEndReason? endReason = null)
        : base(message, inner)
    {
        Code = code;
        ServerCode = serverCode;
        EndReason = endReason;
    }

    /// <summary>What to decide by; the message is for people.</summary>
    public AgentErrorCode Code { get; }

    /// <summary>The code as kokeWM or kokectl sent it, if the failure is theirs.</summary>
    public string? ServerCode { get; }

    /// <summary>Why the grant or the request ended, if that is the failure and kokeWM tells it.</summary>
    public GrantEndReason? EndReason { get; }

    internal static AgentErrorCode CodeOf(string? code) => code switch
    {
        "invalid_request" => AgentErrorCode.InvalidRequest,
        "unsupported" => AgentErrorCode.Unsupported,
        "busy" => AgentErrorCode.Busy,
        "locked" => AgentErrorCode.Locked,
        "inactive_grant" => AgentErrorCode.InactiveGrant,
        "access_not_granted" => AgentErrorCode.AccessNotGranted,
        "target_unavailable" => AgentErrorCode.TargetUnavailable,
        "target_hidden" => AgentErrorCode.TargetHidden,
        "protected_content" => AgentErrorCode.ProtectedContent,
        "stale_observation" => AgentErrorCode.StaleObservation,
        "outside_target" => AgentErrorCode.OutsideTarget,
        "input_held" => AgentErrorCode.InputHeld,
        "limit" => AgentErrorCode.Limit,
        "capture_failed" => AgentErrorCode.CaptureFailed,
        "presentation_unavailable" => AgentErrorCode.PresentationUnavailable,
        "not_found" => AgentErrorCode.NotFound,
        "start_failed" => AgentErrorCode.StartFailed,
        "launch_failed" => AgentErrorCode.LaunchFailed,
        "seat_unsupported" => AgentErrorCode.SeatUnsupported,
        _ => AgentErrorCode.Unknown,
    };

    internal static AgentException Refused(string? code, string? error) =>
        new(CodeOf(code), $"{error ?? "refused"} ({code ?? "no code"})", serverCode: code);

    internal static AgentException Protocol(string message, Exception? inner = null) =>
        new(AgentErrorCode.ProtocolError, message, inner);
}
