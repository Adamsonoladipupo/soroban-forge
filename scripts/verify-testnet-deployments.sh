#!/usr/bin/env bash
# ---------------------------------------------------------------------------
# Soroban Forge - check every contract deployed for the testnet proof.
#
#   bash scripts/verify-testnet-deployments.sh
#
# Read-only, no credentials. For each line of the evidence file it fetches the
# WASM deployed at that contract address on testnet and compares its SHA-256
# with the hash recorded from the v0.2.1 release asset of the same name.
# ---------------------------------------------------------------------------
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

EVIDENCE="${EVIDENCE:-docs/testnet/contracts-v0.2.1.sha256}"
RPC_URL="${RPC_URL:-https://soroban-testnet.stellar.org}"
NETWORK_PASSPHRASE="${NETWORK_PASSPHRASE:-Test SDF Network ; September 2015}"
OUT_DIR="${OUT_DIR:-artifacts/deployed}"

fail() {
  echo "error: $*" >&2
  exit 1
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

command -v stellar >/dev/null 2>&1 || fail "the stellar CLI is required; install it and retry"
[ -s "$EVIDENCE" ] || fail "evidence file missing or empty: $EVIDENCE"
mkdir -p "$OUT_DIR"

checked=0
mismatched=0
while read -r expected contract wasm; do
  [ -n "${expected:-}" ] || continue
  out="$OUT_DIR/$wasm"
  stellar contract fetch --id "$contract" --rpc-url "$RPC_URL" --network-passphrase "$NETWORK_PASSPHRASE" --out-file "$out" \
    || fail "could not fetch the WASM deployed at $contract"
  [ -s "$out" ] || fail "fetched WASM is empty: $out"
  actual="$(sha256_of "$out")"
  checked=$((checked + 1))
  if [ "$actual" = "$expected" ]; then
    printf 'ok        %s  %s  (%s bytes)\n' "$wasm" "$contract" "$(wc -c < "$out" | tr -d ' ')"
  else
    printf 'MISMATCH  %s  %s\n          expected %s\n          got      %s\n' "$wasm" "$contract" "$expected" "$actual"
    mismatched=$((mismatched + 1))
  fi
done < "$EVIDENCE"

[ "$checked" -gt 0 ] || fail "no contracts listed in $EVIDENCE"
[ "$mismatched" -eq 0 ] || fail "$mismatched of $checked deployed contracts do not match the recorded hashes"
echo "all $checked deployed contracts match the recorded release hashes"
