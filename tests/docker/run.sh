#!/usr/bin/env bash
# Prints inside throwaway containers with their own cupsd and no network, so no
# real printer can be reached. Building the images does use the network.
# Each part of test.sh gets its own container; all of them run at once.
# Usage: tests/docker/run.sh [ubuntu:22.04 ubuntu:24.04]
set -euo pipefail
cd "$(dirname "$0")/../.."
[ $# -gt 0 ] || set -- ubuntu:22.04 ubuntu:24.04
parts=(setup pages large options failures eve)

# One after the other: the images share the build stage.
for base in "$@"; do
  docker build -q -f tests/docker/Dockerfile --build-arg "BASE=$base" \
    -t "papir-print-test:${base//[:\/]/-}" . >/dev/null
done

pids=() logs=()
for base in "$@"; do
  results="$PWD/test-output/${base//[:\/]/-}"
  rm -rf "$results"
  for part in "${parts[@]}"; do
    mkdir -p "$results/$part"
    docker run --rm --network none -v "$results/$part:/results" \
      "papir-print-test:${base//[:\/]/-}" "$part" >"$results/$part.log" 2>&1 &
    pids+=($!)
    logs+=("$results/$part.log")
  done
done

status=0
for i in "${!pids[@]}"; do
  code=0
  wait "${pids[i]}" || code=$?
  echo "=== ${logs[i]#"$PWD"/test-output/}"
  cat "${logs[i]}"
  if [ $code -ne 0 ] || [ "$(tail -n 1 "${logs[i]}")" != "ALL PASSED" ]; then
    echo "FAILED (exit $code)"
    status=1
  fi
done
exit $status
