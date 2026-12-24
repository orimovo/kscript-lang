#!/bin/bash
# export.sh SET: merge the profiles of one feature set and write lcov per binary.
set -euo pipefail
set_name=$1
bin=$(dirname "$(find "$(rustc --print sysroot)" -name llvm-profdata | head -1)")
mkdir -p coverage-out coverage-partial
ls -la "$PROFILES/$set_name" | head -20
"$bin/llvm-profdata" merge --failure-mode=all -sparse "$PROFILES/$set_name"/*.profraw -o "$PROFILES/$set_name.profdata"
while read -r binary; do
  name="$set_name.$(basename "$binary").lcov"
  if "$bin/llvm-cov" export --format=lcov --instr-profile="$PROFILES/$set_name.profdata" "$binary" \
    --ignore-filename-regex='/(rustc|registry)/' > "coverage-partial/$name"; then
    mv "coverage-partial/$name" "coverage-out/$name"
    wc -c "coverage-out/$name"
  else
    echo "no profile for $name"
  fi
done < "$PROFILES/$set_name.binaries"
