#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "$1" ]; then
    echo "Usage: $0 TAG" >&2
    exit 1
fi

tag=$1
attempts=11
delay=30

for ((attempt = 1; attempt <= attempts; attempt++)); do
    if output=$(gh release verify "$tag" 2>&1); then
        printf '%s\n' "$output"
        exit 0
    else
        status=$?
    fi

    printf '%s\n' "$output" >&2
    # GitHub generates release attestations asynchronously after publication.
    if [[ "$output" != "no attestations for tag $tag ("* ]]; then
        exit "$status"
    fi
    if [ "$attempt" -eq "$attempts" ]; then
        echo "::error::Release attestation for $tag is still unavailable after $((delay * (attempts - 1))) seconds." >&2
        exit "$status"
    fi
    echo "::notice::Waiting ${delay}s for the release attestation for $tag (attempt $attempt/$attempts)." >&2
    sleep "$delay"
done
