#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Quality gate of the C# policy solution (policy/, M2 plan W3), offline:
#   1) the committed wire code is what protoc 36.x makes of the schema (proto/); KOKE_REGEN=1
#      writes it instead;
#   2) the packages restore from the local NuGet cache alone: an empty local source, the
#      repository's policy/nuget.config only (no feed of the caller's MSBuild variables: the
#      run drops them, scripts/policy-host.sh), and the committed lock files in locked mode, so
#      a missing or changed package fails here instead of being fetched;
#   3) the solution builds and its tests pass, without restoring again;
#   4) kokeWM's end of a session (kokewm-core's app::policy::remote, offline cargo) serves one
#      with the default host just built, and its workspaces' keys and commands are ones kokeWM
#      takes, and kokeWM with that host brings the windows of a monitor that went and came back
#      home (app::policy::tests::homes_csharp, m7 dog2; and a window sent in the default
#      package's expo to another workspace while its monitor is away, m8-plan 3.3): those
#      Rust tests are ignored
#      elsewhere, since they need this build; the launcher
#      (m3-plan H3: the host that builds a policy's source) serves the same session with its
#      built-in default policy when kokeWM names no source, and, supervised as kokeWM supervises
#      it, survives sources that hang, exit 0 or overflow the stack, a source that takes it past
#      its memory limit, and a session's end during a trial without reaching the supervisor's
#      GiveUp (m3-plan H4), and a restart the user asks for tries a source put aside again
#      (issue #65), which reads what its window is called now; told its places as kokeWM tells
#      them, it builds each save of its source and says how it fares in its status file (H5);
#   5) the policy contract's conformance vectors (proto/kokewm/policy/v1/conformance, m2-plan
#      W5) played to that host's executable by koke-policy's conformance test (ignored
#      elsewhere too): kokeWM's check accepts every command, every answer comes in time, and
#      new windows go where FloatingPolicy puts them; it prints how long the answers took;
#   6) the host as the user's sessions run it (scripts/policy-host.sh publish, m2-plan W7):
#      published offline, in Release and framework-dependent, it serves a session too.
#   7) the tree of an installed kokeWM (scripts/stage.sh, m3-plan K2): its published launcher
#      serves a session, and the skel's IDE project builds against the staged SDK without
#      leaving its build in the skel.
#   8) the agent SDK (sdk/), on its own: its locked, offline restore, its build and its tests,
#      and the samples of the skill in data/skills built against it, the REPL's too. Then
#      programs of it, and kokectl, with kokeWM's end of the agent socket (kokewm-core's
#      app::agent::tests::interop, ignored elsewhere).
#   9) the agent consent panel's C# (crates/kokewm-core/panel): its tests, and the committed
#      Rust data is what it generates (scripts/agent-panel.sh check).
# No MSBuild node or compiler server outlives the run (or the memory cap).
#   scripts/check-cs.sh
set -euo pipefail
cd "$(dirname "$0")/.."
# A runaway build or test is killed alone, not by the kernel's OOM killer (scripts/capped.sh).
[[ -n ${KOKEWM_CAPPED:-} ]] || exec scripts/capped.sh --mem 16G --timeout 20m -- "$0" "$@"
# Nothing the gate runs (tests, doctests, build scripts) reaches the user's desktop session:
# a runtime directory and a session bus of its own, and no display (scripts/gate-env.sh).
source scripts/gate-env.sh
# shellcheck source=scripts/policy-host.sh
source scripts/policy-host.sh
policy_host_drop_nuget_feeds
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
export MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0
export TMPDIR="$PWD/target/tmp"
work="$PWD/target/check-cs"
solution=policy/Koke.Policy.slnx
generated=policy/Koke.Policy.Wire/Generated
mkdir -p "$TMPDIR" "$work/empty-feed"

# 1) Generated code. protoc and Google.Protobuf move together (36.x and 3.36.x).
version=$(protoc --version)
if [[ $version != "libprotoc 36."* ]]; then
  echo "check-cs: needs protoc 36.x (Google.Protobuf 3.36.x), found: $version" >&2
  exit 1
fi
inputs=()
while IFS= read -r -d '' file; do
  inputs+=("${file#proto/}")
done < <(find proto -name '*.proto' -print0 | sort -z)
regenerate() {
  rm -rf "$1"
  mkdir -p "$1"
  protoc --proto_path=proto --csharp_out="$1" --csharp_opt=file_extension=.g.cs "${inputs[@]}"
}
if [[ ${KOKE_REGEN:-} == 1 ]]; then
  regenerate "$generated"
  echo "check-cs: wrote $generated"
fi
regenerate "$work/generated"
if ! diff -rq "$generated" "$work/generated"; then
  echo "check-cs: $generated is not what protoc makes of the schema;" \
    "regenerate it with KOKE_REGEN=1 scripts/check-cs.sh" >&2
  exit 1
fi
echo "check-cs: generated code ok"

# 2) Restore, offline.
dotnet restore "$solution" --source "$work/empty-feed" --configfile policy/nuget.config \
  --locked-mode --disable-build-servers

# 3) Build and test.
dotnet build "$solution" --no-restore --disable-build-servers -p:UseSharedCompilation=false
dotnet test "$solution" --no-build --no-restore --disable-build-servers

# 4) kokeWM with the default host.
default_host="$PWD/policy/Koke.Policy.Default/bin/Debug/net11.0/Koke.Policy.Default.dll"
KOKE_TEST_POLICY_HOST="$default_host" \
  cargo test --offline -p kokewm-core --lib -- --ignored --exact \
  app::policy::remote::tests::the_csharp_default_host_serves_a_session \
  app::policy::remote::tests::the_csharp_default_host_switches_workspaces \
  app::policy::tests::homes_csharp::the_csharp_default_host_brings_every_window_home_but_the_one_moved_by_hand \
  app::policy::tests::homes_csharp::the_csharp_default_host_brings_a_window_sent_in_the_expo_home
KOKE_TEST_POLICY_HOST="$PWD/policy/Koke.Policy.Launcher/bin/Debug/net11.0/Koke.Policy.Launcher.dll" \
  cargo test --offline -p kokewm-core --lib -- --ignored --exact \
  app::policy::remote::tests::the_csharp_default_host_serves_a_session \
  app::services::tests::csharp::a_source_that_hangs_is_caught_and_put_aside \
  app::services::tests::csharp::a_source_that_exits_0_is_put_aside \
  app::services::tests::csharp::a_source_that_overflows_its_stack_is_put_aside \
  app::services::tests::csharp::a_source_that_outgrew_the_memory_is_put_aside_without_a_failure \
  app::services::tests::csharp::a_source_past_the_hosts_heap_bound_stops_the_host_alone \
  app::services::tests::csharp::a_restart_asked_for_brings_back_a_source_that_hung_once \
  app::services::tests::csharp::a_restart_asked_for_tries_a_source_that_hangs_once_only \
  app::policy::tests::restarted_csharp::a_source_a_restart_brings_back_reads_what_its_window_is_called_now \
  app::services::tests::csharp::a_session_that_ends_during_a_trial_does_not_put_the_source_aside \
  app::services::tests::csharp::a_saved_source_is_built_and_said_in_the_status

# 5) The contract's conformance, through the default host.
KOKE_TEST_POLICY_HOST="$default_host" \
  cargo test --offline -p koke-policy --test conformance -- --ignored --exact --nocapture \
  the_csharp_default_policy_keeps_the_contract_through_its_host

# 6) The published host.
published="$work/published"
scripts/policy-host.sh publish "$published"
KOKE_TEST_POLICY_HOST="$published/Koke.Policy.Default.dll" \
  cargo test --offline -p kokewm-core --lib -- --ignored --exact \
  app::policy::remote::tests::the_csharp_default_host_serves_a_session

# 7) The tree of an installed kokeWM (scripts/stage.sh, m3-plan K2): the skel and the
#    published launcher, which serves a session; the skel's IDE project builds against the
#    staged SDK and leaves no build in the skel.
stage="$work/stage"
scripts/stage.sh "$stage"
KOKE_TEST_POLICY_HOST="$stage/usr/lib/kokewm/policy/Koke.Policy.Launcher.dll" \
  cargo test --offline -p kokewm-core --lib -- --ignored --exact \
  app::policy::remote::tests::the_csharp_default_host_serves_a_session
XDG_CACHE_HOME="$work/ide-cache" dotnet build "$stage/usr/share/kokewm/skel/policy/Policy.csproj" \
  --source "$work/empty-feed" --disable-build-servers -warnaserror \
  -p:UseSharedCompilation=false -p:KokePolicyLibDir="$stage/usr/lib/kokewm/policy"
for left in data/skel/policy/bin data/skel/policy/obj "$stage/usr/share/kokewm/skel/policy/bin" \
  "$stage/usr/share/kokewm/skel/policy/obj"; do
  if [[ -e $left ]]; then
    echo "check-cs: the IDE project's build is in the skel: $left" >&2
    exit 1
  fi
done
# The IDE project parses as kokeWM's compile does, with no preprocessor symbol defined
# (Codex's D4-04): a copy of it with a file that fails on any symbol the SDK would define
# builds.
probe="$work/ide-probe"
rm -rf "$probe"
cp -R "$stage/usr/share/kokewm/skel/policy" "$probe"
printf '%s\n' '#if DEBUG || TRACE || RELEASE || NET || NETCOREAPP || NET11_0 || NET11_0_OR_GREATER' \
  '#error the IDE project defines a symbol kokeWM does not' '#endif' >"$probe/Probe.cs"
XDG_CACHE_HOME="$work/ide-probe-cache" dotnet build "$probe/Policy.csproj" \
  --source "$work/empty-feed" --disable-build-servers -warnaserror \
  -p:UseSharedCompilation=false -p:KokePolicyLibDir="$stage/usr/lib/kokewm/policy"
# A relative XDG_CACHE_HOME is ignored, as the XDG spec says and kokeWM does (Codex's
# D4-06): the IDE's build goes under $HOME/.cache, never into the project's directory.
# Only evaluated (nothing is built), with a HOME of the gate's.
ide_home="$work/ide-home"
mkdir -p "$ide_home"
for property in BaseOutputPath BaseIntermediateOutputPath; do
  path=$(cd "$probe" && HOME="$ide_home" XDG_CACHE_HOME=cache dotnet msbuild Policy.csproj \
    -nologo -getProperty:"$property" -p:KokePolicyLibDir="$stage/usr/lib/kokewm/policy")
  if [[ $path != "$ide_home/.cache/kokewm/ide/"* ]]; then
    echo "check-cs: with XDG_CACHE_HOME=cache, the IDE project's $property is '$path'," \
      "not under $ide_home/.cache" >&2
    exit 1
  fi
done

# 8) The agent SDK, which shares nothing with the policy solution, and the skill's samples
#    (copied, so that no build is left in data/skills). The REPL's sample is built as a
#    program: its reference is the project's, and the rest is C# as it stands.
agent_solution=sdk/Koke.Agent.slnx
dotnet restore "$agent_solution" --source "$work/empty-feed" --configfile sdk/nuget.config \
  --locked-mode --disable-build-servers
dotnet build "$agent_solution" --no-restore --disable-build-servers -p:UseSharedCompilation=false
dotnet test "$agent_solution" --no-build --no-restore --disable-build-servers
samples="$work/agent-samples"
rm -rf "$samples"
cp -R data/skills/kokewm-computer-use/samples "$samples"
mkdir "$samples/repl-session"
cp "$samples/window-task/window-task.csproj" "$samples/repl-session/repl-session.csproj"
grep -v '^#r ' "$samples/repl-session.csx" >"$samples/repl-session/Program.cs"
sample_builds=()
for sample in window-task desktop-task repl-session; do
  dotnet build "$samples/$sample/$sample.csproj" --source "$work/empty-feed" \
    --disable-build-servers -warnaserror -p:UseSharedCompilation=false \
    -p:KokeAgentSdkDir="$PWD/sdk/Koke.Agent.Sdk/bin/Debug/net11.0" &
  sample_builds+=($!)
done
for build in "${sample_builds[@]}"; do
  wait "$build"
done
cargo build --offline -p kokectl
cargo test --offline -p kokewm-core --lib -- --ignored --exact \
  app::agent::tests::interop::the_sdk_uses_a_window_once_allowed \
  app::agent::tests::interop::the_sdk_tells_its_name_its_seat_and_why_its_grant_ended \
  app::agent::tests::interop::kokectl_uses_a_window_through_a_handle_once_allowed \
  app::agent::tests::interop::kokectl_tells_its_name_its_seat_and_why_its_grant_ended

# 9) The agent consent panel's generated Rust data.
scripts/agent-panel.sh check
