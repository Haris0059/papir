#!/usr/bin/env bash
# Prints inside throwaway containers with their own cupsd and no network, so no
# real printer can be reached. Building the images does use the network.
# Usage: tests/docker/run.sh [ubuntu:22.04 ubuntu:24.04]
set -euo pipefail
cd "$(dirname "$0")/../.."
[ $# -gt 0 ] || set -- ubuntu:22.04 ubuntu:24.04
status=0
for base in "$@"; do
  image="papir-print-test:${base//[:\/]/-}"
  docker build -q -f tests/docker/Dockerfile --build-arg "BASE=$base" -t "$image" . >/dev/null
  echo "=== $base"
  results="$PWD/test-output/${base//[:\/]/-}"
  rm -rf "$results"
  mkdir -p "$results"
  docker run --rm --network none -v "$results:/results" "$image" || status=1
done
exit $status
