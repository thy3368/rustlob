"""针对刚启动的默认本地网关运行，账户仅用于本地测试。"""
import json
import time
from decimal import Decimal
from queue import Queue

import websocket
from eth_account import Account
from hyperliquid.exchange import Exchange
from hyperliquid.info import Info
from hyperliquid.utils.signing import sign_l1_action
from hyperliquid.utils.types import Cloid

URL = "http://127.0.0.1:39006"
wallet = Account.from_key((1).to_bytes(32, "big"))
user = wallet.address.lower()
exchange = Exchange(wallet, URL, timeout=20)
info = Info(URL, timeout=20)


def signed(action, signer=wallet):
    nonce = int(time.time() * 1000)
    sig = sign_l1_action(signer, action, None, nonce, None, False)
    return dict(action=action, nonce=nonce, signature=sig)


def receive(channel):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        msg = json.loads(ws.recv())
        assert msg["channel"] != "error", msg
        if msg["channel"] == channel:
            return msg["data"]
    raise TimeoutError(channel)


def post_action(body):
    req = dict(type="action", payload=body)
    ws.send(json.dumps(dict(method="post", id=1, request=req)))
    return receive("post")["response"]["payload"]


def hold():
    return Decimal(next(b["hold"] for b in info.spot_user_state(user)["balances"] if b["coin"] == "USDT"))


try:
    assert info.name_to_asset("BTC/USDT") == 10000
    updates = Queue()
    info.subscribe(dict(type="orderUpdates", user=user), updates.put)
    updates.get(timeout=8)
    ws = websocket.create_connection(URL.replace("http", "ws") + "/ws", timeout=15)
    for s in [dict(type="l2Book", coin="@0"), dict(type="spotState", user=user, isPortfolioMargin=False)]:
        ws.send(json.dumps(dict(method="subscribe", subscription=s)))
        receive(s["type"])
    before = hold()
    cloid = Cloid.from_int(time.time_ns())
    result = exchange.order("BTC/USDT", True, 2, 100, {"limit": {"tif": "Gtc"}}, cloid=cloid)
    print(result)
    oid = result["response"]["data"]["statuses"][0]["resting"]["oid"]
    assert any(o["oid"] == oid for o in info.open_orders(user))
    assert hold() > before
    req = dict(type="info", payload=dict(type="orderStatus", user=user, oid=oid))
    ws.send(json.dumps(dict(method="post", id=2, request=req)))
    assert receive("post")["response"]["payload"]["order"]["status"] == "open"
    assert updates.get(timeout=8)["data"][0]["status"] == "open"
    assert receive("l2Book")["levels"][0][0]["px"] == "100"
    assert receive("spotState")["spotState"] == info.spot_user_state(user)
    cancel = dict(type="cancel", cancels=[dict(a=10000, o=oid)])
    assert post_action(signed(cancel, Account.create()))["status"] == "err"
    payload = signed(cancel)
    assert post_action(payload)["response"]["data"]["statuses"] == ["success"]
    assert exchange.post("/exchange", payload)["status"] == "err"
    assert info.query_order_by_oid(user, oid)["order"]["status"] == "canceled"
    assert info.query_order_by_cloid(user, cloid)["order"]["status"] == "canceled"
    assert hold() == before
    assert updates.get(timeout=8)["data"][0]["status"] == "canceled"
    ws.close()
    print("SDK / HTTP / WS passed")
finally:
    info.disconnect_websocket()
