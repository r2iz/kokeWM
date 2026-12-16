#!/usr/bin/env bash
# Regenerates the C# message classes from the spike's .proto.
set -euo pipefail
cd "$(dirname "$0")"
protoc --proto_path=proto --csharp_out=cs/Koke.Policy.Wire/Generated \
  --csharp_opt=file_extension=.g.cs proto/kokewm/policy/v1/policy.proto
