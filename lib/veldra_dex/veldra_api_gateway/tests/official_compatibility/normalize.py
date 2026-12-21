"""从原始行情裁剪固定样例；保留响应字段和类型，不比较市场规模。"""
import hashlib
import json
from pathlib import Path


def digest(obj):
    return hashlib.sha256(json.dumps(obj, separators=(",", ":"), ensure_ascii=False).encode()).hexdigest()


def excerpt(key, body):
    if key == "info/allMids":
        return {"BTC": body["BTC"]}
    if key == "ws/allMids":
        return {"channel": body["channel"], "data": {"mids": {"BTC": body["data"]["mids"]["BTC"]}}}
    if key == "info/meta":
        return dict(body, universe=body["universe"][:1], marginTables=body["marginTables"][:1])
    if key == "info/metaAndAssetCtxs":
        return [excerpt("info/meta", body[0]), body[1][:1]]
    if key == "info/spotMeta":
        return dict(body, universe=body["universe"][:1], tokens=body["tokens"][:2])
    if key in ("info/recentTrades", "info/outcomeTemplates", "info/perpsAtOpenInterestCap"):
        return body[:1]
    if key == "ws/trades":
        return dict(body, data=body["data"][:1])
    return body


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser()
    parser.add_argument("raw", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    for src in args.raw.glob("*/*.json"):
        key = src.parent.name + "/" + src.stem
        record = json.loads(src.read_text())
        if digest(record["response"]) != record["sha256"]:
            raise ValueError(key)
        record["response"] = excerpt(key, record["response"])
        dst = args.out / (key + ".json")
        dst.parent.mkdir(parents=True, exist_ok=True)
        with dst.open("x") as f:
            json.dump(record, f, ensure_ascii=False, indent=2)
            f.write("\n")
