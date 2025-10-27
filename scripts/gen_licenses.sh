#!/usr/bin/env bash
set -euo pipefail

# Usage: scripts/gen_licenses.sh [OUTPUT_MD] [GEN_SCRIPT]
# Defaults:
#   OUTPUT_MD = doc/OPEN_SOURCE_LICENSES.md
#   GEN_SCRIPT = gen_licenses_file.py

OUT_MD="${1:-OPEN_SOURCE_LICENSES.md}"
GEN_SCRIPT="${2:-gen_licenses_file.py}"

# If not found in CWD, try scripts/
if [[ ! -f "$GEN_SCRIPT" ]]; then
  if [[ -f "scripts/$GEN_SCRIPT" ]]; then
    GEN_SCRIPT="scripts/$GEN_SCRIPT"
  fi
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "error: cargo not found on PATH" >&2
  exit 1
fi

if ! command -v cargo-attribution >/dev/null 2>&1; then
  echo "info: installing cargo-attribution (once per machine)"
  cargo install cargo-attribution >/dev/null
fi

# Android target triples
targets=(
  aarch64-linux-android
  armv7-linux-androideabi
  x86_64-linux-android
  i686-linux-android
)

# Ensure rust targets exist (idempotent)
for t in "${targets[@]}"; do
  rustup target add "$t" || true
done

attr_dirs=()
for t in "${targets[@]}"; do
  out="attribution-$t"
  echo "==> Generating attribution for $t → $out"
  cargo attribution \
    --only-normal-dependencies \
    --filter-platform "$t" \
    --all-features \
    --output-dir "$out"
  attr_dirs+=("$out")
done

echo "==> Consolidating into $OUT_MD"
python3 "$GEN_SCRIPT" "$OUT_MD" "${attr_dirs[@]}"
echo "ok: wrote $OUT_MD"
