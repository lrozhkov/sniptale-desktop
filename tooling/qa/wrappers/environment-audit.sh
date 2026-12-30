#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
# shellcheck source=../runtime/lib.sh
source "$ROOT/tooling/qa/runtime/lib.sh"
source "$ROOT/tooling/qa/runtime/script-tools-env.sh"
script_tools_env "$ROOT"
cd "$ROOT"
mode=default
audit_args=()
if [[ "${1:-}" == --local-dependencies ]]; then
  mode=local-dependencies
  audit_args+=(--local-dependencies)
  shift
fi
if [[ $# == 2 && "$1" == --output && -n "$2" ]]; then
  audit_args+=("--output=$2")
elif [[ $# == 1 && "$1" == --output=?* ]]; then
  audit_args+=("$1")
elif [[ $# != 0 ]]; then
  printf 'Usage: environment-audit.sh [--local-dependencies] [--output PATH]\n' >&2
  exit 2
fi
qa_init "qa:environment-audit" blocking "$mode"
qa_step "advisory-bound security update policy" python3 -m tooling.qa.runtime.security_updates
qa_step "build and QA tool advisories" python3 -m tooling.qa.runtime.environment_audit "${audit_args[@]}"
qa_fail_if_any "environment audit summary"
