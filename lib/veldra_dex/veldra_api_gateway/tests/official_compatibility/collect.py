"""仅采集公开行情，追加到独立候选目录，不读取本地网关。"""
import argparse
import hashlib
import json
import time
from datetime import datetime, timezone
from pathlib import Path

import requests
import websocket

HTTP = "https://api.hyperliquid.xyz/info"
WS = "wss://api.hyperliquid.xyz/ws"
INFO = ("allMids", "meta", "metaAndAssetCtxs", "spotMeta", "l2Book", "recentTrades",
        "perpsAtOpenInterestCap", "outcomeTemplates")
CHANNELS = ("l2Book", "bbo", "trades", "allMids")


def save(folder, key, source, request, response, status):
    path = folder / (key + ".json")
    path.parent.mkdir(parents=True, exist_ok=True)
    body = json.dumps(response, separators=(",", ":"), ensure_ascii=False)
    record = dict(source=source, request=request, status=status, response=response,
                  captured_at=datetime.now(timezone.utc).isoformat(),
                  sha256=hashlib.sha256(body.encode()).hexdigest())
    with path.open("x") as f:
        json.dump(record, f, ensure_ascii=False)
        f.write("\n")
    print(key, len(body), flush=True)


def collect(folder):
    for name in INFO:
        query = {"type": name}
        if name in ("l2Book", "recentTrades"):
            query["coin"] = "BTC"
        result = requests.post(HTTP, json=query, timeout=20)
        result.raise_for_status()
        save(folder, "info/" + name, HTTP, query, result.json(), result.status_code)
    for name in CHANNELS:
        sub = {"type": name}
        if name != "allMids":
            sub["coin"] = "BTC"
        ws = websocket.create_connection(WS, timeout=15)
        try:
            for method in ("subscribe", "unsubscribe"):
                req = dict(method=method, subscription=sub)
                ws.send(json.dumps(req))
                end = time.monotonic() + 20
                while time.monotonic() < end:
                    msg = json.loads(ws.recv())
                    if msg["channel"] == "subscriptionResponse" and msg["data"]["method"] == method:
                        if name == "l2Book":
                            save(folder, "ws/" + method, WS, req, msg, 101)
                        break
                else:
                    raise TimeoutError(req)
                if method == "subscribe":
                    msg = json.loads(ws.recv())
                    if msg["channel"] != name:
                        raise ValueError(msg)
                    save(folder, "ws/" + name, WS, req, msg, 101)
        finally:
            ws.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    collect(parser.parse_args().folder)
