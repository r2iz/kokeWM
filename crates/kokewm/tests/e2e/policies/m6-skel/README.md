<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M6's skel policy (pinned)

`policy/Default.cs` and `skel.toml` are from the installed M6 session (c9698c24, the m3
branch's M6 close), written against the SDK's third API version. The IDE-only
`policy/Policy.csproj` has been retargeted to .NET 11 with C# 14. The launcher ignores it.
`nested_effects_source::nested_m6_skel_policy_on_sdk4` builds `Default.cs` with M7's launcher against
the SDK of the fourth stage, as the user's move does. Keep the source and `skel.toml` pinned to
the user's copy, which M7 does not change.
