#!/usr/bin/env bash
set -Eeuo pipefail
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd); a=(); skip=0
while (($#)); do case "$1" in --skip-reanalysis) skip=1; shift;; --strict-signature|--output-root|--index|--base-url) a+=("$1"); shift; if [[ ${a[-1]} != --strict-signature ]]; then a+=("$1"); shift; fi;; --help|-h) exec "$ROOT/scripts/download_hl_node.sh" --help;; *) echo "error: unknown option $1" >&2; exit 2;; esac; done
"$ROOT/scripts/download_hl_node.sh" "${a[@]}"; ((skip)) && a+=(--skip-reanalysis); exec "$ROOT/scripts/generate_hl_node_rea_evidence.sh" "${a[@]}"
exit 0
<<'LEGACY'
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
OUT="$ROOT/study/hl_node_compat"; BASE=https://binaries.hyperliquid.xyz/Mainnet; V=; STRICT=0; SKIP=0; REA_BIN=${REA_BIN:-rea}
help(){ cat <<'EOF'
Usage: fetch_hl_node_rea_evidence.sh [--output-root DIR] [--index N] [--base-url URL] [--strict-signature] [--skip-reanalysis] [--help]
EOF
}
die(){ echo "error: $*" >&2; exit 1; }
while (($#)); do
 case "$1" in
  --output-root) (($#>1))||die value; OUT=$2; shift 2;;
  --index) (($#>1))||die value; V=$2; shift 2;;
  --base-url) (($#>1))||die value; BASE=${2%/}; shift 2;;
  --strict-signature) STRICT=1; shift;; --skip-reanalysis) SKIP=1; shift;; --help|-h) help; exit;; *) die "unknown option $1";;
 esac
done
[[ -n "$V" ]] || V=$(curl -fsSL "$BASE/active") || die active
V=$(tr -d '[:space:]' <<<"$V"); [[ "$V" =~ ^[0-9]+$ ]] || die "active is not numeric"
A="$OUT/artifacts/$V"; E="$OUT/evidence/$V"; B="$A/hl-node"; mkdir -p "$A" "$E"
get(){ [[ -s "$2" ]] && return; local t; t=$(mktemp "$2.tmp.XXXX"); curl -fLsS "$1" -o "$t" || { rm -f "$t"; die download; }; [[ -s "$t" ]]||die empty; mv "$t" "$2"; }
URL="$BASE/$V/hl-node"; get "$URL" "$B"; get "$BASE/$V/hl-node.asc" "$A/hl-node.asc"; get "$BASE/$V/node_metadata.json" "$A/node_metadata.json"
if [[ ! -s "$A/pub_key.asc" ]]; then
  t=$(mktemp "$A/pub_key.asc.tmp.XXXX")
  if curl -fLsS https://raw.githubusercontent.com/hyperliquid-dex/node/main/pub_key.asc -o "$t" && [[ -s "$t" ]]; then mv "$t" "$A/pub_key.asc"; else rm -f "$t"; echo 'warning: public key unavailable; signature is unverified' >&2; fi
fi
hash(){ shasum -a 256 "$1"|awk '{print $1}'; }; sz(){ stat -f '%z' "$1" 2>/dev/null||stat -c '%s' "$1"; }
sig=unverified; detail='gpg unavailable or verification failed'; if command -v gpg >/dev/null 2>&1; then G=$(mktemp -d); chmod 700 "$G"; if GNUPGHOME="$G" gpg --batch --import "$A/pub_key.asc" >/dev/null 2>&1 && GNUPGHOME="$G" gpg --batch --verify "$A/hl-node.asc" "$B" >/dev/null 2>&1; then sig=verified; detail='gpg detached signature verified'; fi; rm -rf "$G"; fi
[[ $STRICT == 0 || $sig == verified ]] || die signature
fallback(){ jq -n --arg o "$1" '{schema_version:1,operation:$o,status:"unavailable",limitations:["function-level analysis unavailable; decompilation unavailable; provider not configured"]}' > "$2"; }
run(){ local o=$1 f=$2; shift 2; [[ $SKIP == 1 && -s $f ]]&&return; if ! command -v "$REA_BIN" >/dev/null 2>&1 || ! "$REA_BIN" "$@" > "$f.tmp" 2>/dev/null; then fallback "$o" "$f"; elif [[ ! -s "$f" && -s "$f.tmp" ]]; then mv "$f.tmp" "$f"; fi; rm -f "$f.tmp"; [[ -s "$f" ]] || fallback "$o" "$f"; }
run inspect-artifact "$E/artifact-overview.json" inspect-artifact "$B" --detail summary --evidence_output "$E/artifact-overview.json"
run inspect-rust-binary "$E/rust-binary.json" inspect-rust-binary "$B" --evidence_output "$E/rust-binary.json"
run inspect-binary-layout "$E/binary-layout.json" inspect-binary-layout "$B" --evidence_output "$E/binary-layout.json"
run inspect-elf-notes "$E/elf-notes.json" inspect-elf-notes "$B" --evidence_output "$E/elf-notes.json" --max-file-bytes 120000000
run analyze "$E/analysis.json" analyze "$B" --evidence_output "$E/analysis.json"
[[ -s "$E/strings.json" ]]||fallback search "$E/strings.json"
files=$(find "$E" -maxdepth 1 -name '*.json' ! -name evidence-manifest.json -print|sort|while read -r f; do jq -cn --arg p "${f#$ROOT/}" --arg h "$(hash "$f")" --argjson s "$(sz "$f")" '{path:$p,sha256:$h,size:$s}'; done|jq -s .)
jq -n --arg v "$V" --arg p "${B#$ROOT/}" --arg u "$URL" --arg h "$(hash "$B")" --argjson s "$(sz "$B")" --arg sig "$sig" --arg d "$detail" --argjson f "$files" '{version:$v,artifact_path:$p,artifact_sha256:$h,artifact_size:$s,source_url:$u,downloaded_at:(now|todate),signature_status:$sig,signature_detail:$d,rea_cli_version:"unknown",evidence_files:$f,limitations:["Static observations only; hl-node was not executed.","Function-level analysis unavailable without provider."]}' > "$E/download-manifest.json"
cp "$E/download-manifest.json" "$E/evidence-manifest.json"
LEGACY
