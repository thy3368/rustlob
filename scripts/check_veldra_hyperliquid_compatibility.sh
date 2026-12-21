#!/usr/bin/env bash
# 固定协议回归。仅安装依赖需要外网，所有网关请求均使用回环地址。
set -euo pipefail
cd "$(dirname "$0")/.."
gateway=lib/veldra_dex/veldra_api_gateway
suite="$gateway/tests/sdk_compatibility"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
mkdir -p "$CARGO_TARGET_DIR"
export CARGO_TARGET_DIR="$(cd "$CARGO_TARGET_DIR" && pwd)"
report="$CARGO_TARGET_DIR/hyperliquid-compatibility.json"
stage=environment
failure_report() {
    printf '{"result":"FAIL","stage":"%s"}\n' "$stage" > "$report"
}
failure_report
export NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost
export PYTHONDONTWRITEBYTECODE=1
unset PYTHONPATH
venv="${HL_COMPAT_VENV:-$CARGO_TARGET_DIR/hl-compat-venv}"
python="$venv/bin/python"
tmp=$(mktemp -d)
trap 'if [[ $? -ne 0 ]]; then failure_report; fi; rm -rf "$tmp"' EXIT

check_sdk() {
    "$python" - "$suite/requirements.txt" <<'PY'
import hashlib
import json
import sys
from importlib.metadata import distribution, version
from pathlib import Path

import hyperliquid

sdk = distribution("hyperliquid-python-sdk")
source = json.loads(sdk.read_text("direct_url.json") or "{}")
commit = source.get("vcs_info", {}).get("commit_id")
requirements = Path(sys.argv[1]).read_text().splitlines()
root = Path(hyperliquid.__file__).parent
digest = hashlib.sha256()
for file in sorted(root.rglob("*.py")):
    digest.update(file.relative_to(root).as_posix().encode() + b"\0" + file.read_bytes() + b"\0")
if digest.hexdigest() != "e80f7d89aa1b46f00b39182a827861fe32f1827593e8d984d764173c274c0894":
    sys.exit("SDK source digest mismatch")
if (sdk.version != "0.24.0" or
        (commit and requirements[0] != f"hyperliquid-python-sdk @ git+{source.get('url')}@{commit}") or
        requirements[1] != "websocket-client==" + version("websocket-client")):
    sys.exit("SDK source or version mismatch")
print(f"[PASS] Official Python SDK {sdk.version} ({commit or digest.hexdigest()})")
PY
}

if [[ -n "${HL_COMPAT_VENV:-}" ]]; then
    # 外部提供的离线环境只读，必须通过同一份 SDK 源码校验。
    check_sdk
else
    if [[ ! -x "$python" ]]; then
        python3 -m venv "$venv"
    fi
    if ! check_sdk 2>/dev/null; then
        "$python" -m pip install --timeout 90 --disable-pip-version-check -r "$suite/requirements.txt"
        check_sdk
    fi
    "$python" -m pip check
fi
stage=contracts
"$python" "$suite/test_contracts.py"
stage=build
"$python" "$suite/workspace.py" "$tmp/workspace"
manifest="$tmp/workspace/Cargo.toml"
cargo build --manifest-path "$manifest" --locked -p example_veldra_api_gateway --bins
stage=vectors
"$python" "$suite/vectors.py" "$tmp/sdk.json"
diff -u "$gateway/fixtures/exchange/sdk.json" "$tmp/sdk.json"
echo '[PASS] SDK signing vectors'

stage=rust
cargo test --manifest-path "$manifest" --locked -p example_veldra_api_gateway -p veldra_exchange_protocol -p veldra_sdk \
    | tee "$tmp/rust.log"
if grep -Eq '[1-9][0-9]* ignored|[1-9][0-9]* filtered out' "$tmp/rust.log"; then
    echo 'Rust tests skipped' >&2
    exit 1
fi
echo '[PASS] Rust regression tests'
stage=blackbox
"$python" "$suite/blackbox.py" --report "$report"
echo '[PASS] Hyperliquid compatibility'
