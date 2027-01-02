#!/usr/bin/env bash
set -euo pipefail

# A freshly created image can still be locked when hdiutil returns.
for delay in 1 2 4 8 0; do
    if output=$(LC_ALL=C hdiutil "$@" 2>&1); then
        printf '%s\n' "$output"
        exit 0
    else
        status=$?
    fi
    printf '%s\n' "$output" >&2
    case "$output" in
        *'Resource temporarily unavailable'*|*'Resource busy'*) ;;
        *) exit "$status" ;;
    esac
    if (( delay == 0 )); then exit "$status"; fi
    echo "Retrying hdiutil $1 in ${delay}s" >&2
    sleep "$delay"
done
