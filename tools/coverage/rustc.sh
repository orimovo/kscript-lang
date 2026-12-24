#!/bin/bash
# RUSTC_WORKSPACE_WRAPPER: instruments the command line tools and the meter only.
# The runtime templates that build.rs links into built programs stay as they are.
rustc=$1
shift
crate=
previous=
for word in "$@"; do
  [ "$previous" = --crate-name ] && crate=$word
  previous=$word
done
case "$crate" in
  # Continuous mode (%c) on Linux needs relocated counters. Servers are killed by
  # the tests, so a profile written at exit would lose them.
  kscript | kscript_fmt | kscript_css | kscript_meter)
    exec "$rustc" "$@" -C instrument-coverage -C llvm-args=-runtime-counter-relocation ;;
esac
exec "$rustc" "$@"
