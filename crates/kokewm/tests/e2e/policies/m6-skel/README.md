<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M6's skel policy (pinned)

`policy/Default.cs`, `policy/Policy.csproj` and `skel.toml` are `data/skel/` of the commit the
user's installed M6 session runs (c9698c24, the m3 branch's M6 close), byte for byte: the policy
M6 copied into a user's configuration directory, written against the SDK's third API version.
`nested_effects_source::nested_m6_skel_policy_on_sdk4` builds it with M7's launcher against
the SDK of the fourth stage, as the user's move does. Do not edit these files: they stand for
the user's copy, which M7 does not change.
