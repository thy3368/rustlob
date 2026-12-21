"""从根工作区抽取三个互相依赖的 crate，避免依赖未检出的其他成员。"""
import json
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

CRATES = ["veldra_api_gateway", "veldra_exchange_protocol", "veldra_sdk"]


def packages(lock):
    rows = tomllib.loads(lock.read_text())["package"]
    return {(p["name"], p["version"], p.get("source"), p.get("checksum")) for p in rows}


def prepare(dest):
    source = Path("lib/veldra_dex")
    root = Path("Cargo.toml").read_text()
    start = root.index("members", root.index("[workspace]"))
    end = root.index("]", start) + 1
    members = [str(source / name) for name in CRATES]
    if not set(members) <= set(tomllib.loads(root)["workspace"]["members"]):
        raise ValueError("gateway crates missing from Cargo workspace")
    for member in members:
        shutil.copytree(member, dest / member, ignore=shutil.ignore_patterns("target", "__pycache__", ".venv"))
    (dest / "Cargo.toml").write_text(root[:start] + "members = " + json.dumps(members) + root[end:])
    lock = Path("Cargo.lock")
    subset = dest / "Cargo.lock"
    shutil.copyfile(lock, subset)
    # Cargo 会移除无关成员。若解析引入新版本、来源或校验和，在编译前失败。
    subprocess.run(["cargo", "tree", "--manifest-path", str(dest / "Cargo.toml"),
                    "--workspace", "--depth", "0"], check=True)
    unexpected = packages(subset) - packages(lock)
    if unexpected:
        raise ValueError(f"dependencies absent from root Cargo.lock: {unexpected}")


if __name__ == "__main__":
    prepare(Path(sys.argv[1]))
