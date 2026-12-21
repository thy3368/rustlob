"""独立使用官方响应样例。无需导入本地 contracts.json。"""
import re

DECIMAL = re.compile(r"-?[0-9]+(?:\.[0-9]+)?")
FIXED = {"type", "channel", "status", "method", "coin", "fast"}


def compare(sample, actual, path):
    def require(ok, expected):
        if not ok:
            raise AssertionError(f"{path}: expected {expected}, got {str(actual)[:180]}")

    field = path.rsplit(".", 1)[-1]
    if field in ("fullName", "evmContract") and "spotMeta.tokens[" in path:
        if actual is None:
            return
        if field == "fullName":
            require(isinstance(actual, str), "nullable string")
            return
    require(type(actual) is type(sample), type(sample).__name__)
    if isinstance(sample, dict):
        if path in ("info/allMids", "ws/allMids.data.mids"):
            require("BTC" in actual, "BTC price")
            for symbol, px in actual.items():
                compare(sample["BTC"], px, f"{path}.{symbol}")
            return
        for k, child in sample.items():
            if k not in actual:
                raise AssertionError(f"{path}.{k}: missing required field")
            compare(child, actual[k], f"{path}.{k}")
    elif isinstance(sample, list):
        if not sample:
            require(not actual, "empty list")
            return
        pair = (path == "info/metaAndAssetCtxs" or field in
                ("levels", "bbo", "users", "impactPxs", "statuses") or
                re.search(r"\.(marginTables\[\d+\]|universe\[\d+\]\.tokens)$", path))
        require(len(actual) == len(sample) if pair else bool(actual),
                f"{len(sample)} items" if pair else "non-empty list")
        for i, item in enumerate(actual):
            compare(sample[i if pair else 0], item, f"{path}[{i}]")
    elif field in FIXED or sample == "success":
        require(sample == actual, repr(sample))
    elif field == "side":
        require(actual in ("A", "B"), "A or B")
    elif isinstance(sample, str) and DECIMAL.fullmatch(sample):
        require(DECIMAL.fullmatch(actual), "decimal string")
    elif field == "error":
        require(actual.strip(), "non-empty error")
    elif field in ("time", "oid"):
        require(actual > 0, "positive integer")
