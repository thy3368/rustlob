"""仅连接临时回环地址，两个进程均在结束时关闭。"""
import argparse
import base64
import signal
import sys
import json
import os
from queue import Queue
import socket
import subprocess
import time
import zlib
from contextlib import contextmanager
from pathlib import Path

import requests
import websocket
from eth_account import Account
from hyperliquid.api import API
from hyperliquid.exchange import Exchange
from contracts import Contracts
from hyperliquid.info import Info
from hyperliquid.utils import signing

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root / "tests"))
from official_compatibility.coverage import Evidence

wallet = Account.from_key(bytes([1]) * 32)
user = wallet.address.lower()
other = Account.from_key(bytes([2]) * 32)
last = 0


def nonce():
    global last
    last = max(last + 1, time.time_ns() // 1000000)
    return last


@contextmanager
def server(name):
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        addr = "127.0.0.1:%d" % probe.getsockname()[1]
    url = "http://" + addr
    path = Path(os.environ.get("CARGO_TARGET_DIR", root.parents[2] / "target")) / "debug" / name
    env = dict(os.environ, VELDRA_NETWORK="testnet", VELDRA_GATEWAY_ADDR=addr, VELDRA_ACCOUNTS=user)
    proc = subprocess.Popen([path], env=env)
    try:
        for _ in range(600):
            assert proc.poll() is None
            try:
                requests.get(url, timeout=1)
                break
            except requests.ConnectionError:
                time.sleep(.05)
        else:
            raise TimeoutError(name)
        yield url
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def signed(action, key=wallet, expiry=None, main=False):
    n = nonce()
    sig = signing.sign_l1_action(key, action, None, n, expiry, main)
    return dict(action=action, nonce=n, signature=sig, expiresAfter=expiry)


def decode(data):
    return json.loads(zlib.decompress(base64.b64decode(data, validate=True), -15))


def ws_suite(url, info):
    client = Info(url)
    try:
        received = Queue()
        sub = dict(type="l2Book", coin="BTC")
        subscription_id = client.subscribe(sub, received.put)
        snapshot = received.get(timeout=5)["data"]
        assert snapshot["coin"] == "BTC"
        assert received.get(timeout=5)["data"]["time"] > snapshot["time"]
        assert client.unsubscribe(sub, subscription_id)
    finally:
        client.disconnect_websocket()
    ws = websocket.create_connection(url.replace("http:", "ws:") + "/ws", timeout=5)

    def call(**msg):
        ws.send(json.dumps(msg))
        return json.loads(ws.recv())

    ws.ping(b"health")
    opcode, payload = ws.recv_data(control_frame=True)
    assert opcode == websocket.ABNF.OPCODE_PONG and payload == b"health"
    assert call(method="ping") == {"channel": "pong"}
    assert call(method="subscribe", subscription={"type": "bad"})["channel"] == "error"
    for q in json.loads((root / "fixtures/info/queries.json").read_text()):
        result = info.post("/info", q)
        evidence.info(q, result, info.last_status)
        contracts.observe("info", q["type"], result)
        reply = call(method="post", id=nonce(), request=dict(type="info", payload=q))
        assert reply["data"]["id"] == last
        assert reply["data"]["response"] == dict(type="info", payload=result), (q, reply)
    payload = signed(dict(type="order", orders=[dict(a=0, b=True, p="63000", s="0.01", r=False,
                                                     t={"limit": {"tif": "Gtc"}})], grouping="na"))
    reply = call(method="post", id=0, request=dict(type="action", payload=payload))
    assert reply["data"]["response"]["payload"]["status"] == "ok", reply
    assert info.post("/exchange", payload)["status"] == "err"
    for sub in json.loads((root / "fixtures/ws/subscriptions.json").read_text()):
        request = dict(method="subscribe", subscription=sub)
        ack = call(**request)
        if sub["type"] == "l2Book":
            evidence.ws("subscribe", request, ack)
        assert ack["channel"] == "subscriptionResponse", (sub, ack)
        frame = json.loads(ws.recv())
        assert frame["channel"] == ("user" if sub["type"] == "userEvents" else sub["type"]), frame
        if sub["type"] in ("pac", "sac", "fastAssetCtxs"):
            frame["data"] = decode(frame["data"])
            assert frame["data"]
        evidence.ws(sub["type"], request, frame)
        contracts.observe("ws", sub["type"], frame)
        if sub["type"] == "l2":
            assert call(method="subscribe", subscription=sub)["channel"] == "error"
            book = frame["data"]["s"]
            delta = decode(json.loads(ws.recv())["data"]["c"])
            assert delta["c"] == "BTC" and delta["t"] > book["time"]
            assert delta["l"][0][0]["p"] == book["levels"][0][0]["px"]
            assert json.loads(ws.recv())["data"]["u"]["t"] > delta["t"]
        request = dict(method="unsubscribe", subscription=sub)
        ack = call(**request)
        if sub["type"] == "l2Book":
            evidence.ws("unsubscribe", request, ack)
        assert ack["data"]["method"] == "unsubscribe", ack
    ws.close()


def nonempty(info, kind):
    rows = info.post("/info", dict(type=kind, user=user))
    assert isinstance(rows, list) and len(rows) == 1, (kind, rows)
    contracts.observe("info", kind, rows)
    evidence.stateful.add(kind)
    return rows[0]


def actions(info, ex):
    destination = other.address.lower()
    transfer = dict(destination=destination, sourceDex="", destinationDex="spot",
                    token="USDC:0x" + "0"*31 + "1", amount="1", fromSubAccount="")
    order = dict(a=0, b=True, p="62500", s="0.01", r=False, t={"limit": {"tif": "Gtc"}},
                 c="0x" + "11"*16)

    def l1(kind, **fields):
        reply = info.post("/exchange", signed(dict(type=kind, **fields)))
        assert reply["status"] == "ok", (kind, reply)
        return reply["response"].get("data")

    def typed(kind, signer, **fields):
        n = nonce()
        key = "time" if kind in ("withdraw3", "spotSend", "usdSend") else "nonce"
        action = dict(type=kind, **fields, **{key: n})
        sig = signer(wallet, action, False)
        result = info.post("/exchange", dict(action=action, nonce=n, signature=sig))
        assert result["status"] == "ok", (kind, result)

    oid = l1("order", orders=[order], grouping="na")["statuses"][0]["resting"]["oid"]
    assert l1("modify", oid=oid, order=order)["statuses"][0]["resting"]
    assert l1("cancelByCloid", cancels=[dict(asset=0, cloid=order["c"])])["statuses"] == ["success"]
    # 限价单、部分失败的批量单和两类触发单均经真实签名入口。
    def place(*rules):
        orders = [dict(a=0, b=True, p=price, s="0.01", r=False, t=rule) for price, rule in rules]
        return l1("order", orders=orders, grouping="na")["statuses"]

    alo = {"limit": {"tif": "Alo"}}
    assert place(("70000", alo))[0]["error"]
    batch = place(("62000", alo), ("70000", alo))
    assert batch[0]["resting"]["oid"] and batch[1]["error"]
    for mode in ("tp", "sl"):
        trigger = {"trigger": {"isMarket": True, "triggerPx": "64000", "tpsl": mode}}
        assert place(("64000", trigger)) == ["waitingForTrigger"]
    twap = l1("twapOrder", twap=dict(a=0, b=True, s="1", r=False, m=5, t=False))
    assert l1("twapCancel", a=0, t=twap["status"]["running"]["twapId"])["status"] == "success"
    assert l1("trailingStop", asset=0, isBuy=False, sz="1", reduceOnly=True,
              retracement={"pct": "1%"}, activationPx=None)["oid"] > 0
    l1("scheduleCancel", time=nonce()+60000)
    l1("scheduleCancel")
    l1("updateIsolatedMargin", asset=0, isBuy=True, ntli=100)
    l1("topUpIsolatedOnlyMargin", asset=1, leverage=2)
    l1("reserveRequestWeight", weight=100)
    l1("setReferrer", code="LOCAL")
    l1("evmUserModify", usingBigBlocks=True)
    l1("agentEnableDexAbstraction")
    l1("agentSetAbstraction", abstraction="u")
    l1("agentSendAsset", **transfer)
    sub = l1("createSubAccount", name="demo")
    l1("subAccountTransfer", subAccountUser=sub, isDeposit=True, usd=1000)
    l1("subAccountSpotTransfer", subAccountUser=sub, isDeposit=True, token=transfer["token"], amount="1")
    l1("vaultTransfer", vaultAddress=destination, isDeposit=True, usd=5000)
    l1("hip3LiquidatorTransfer", dex="xyz", ntl=100, isDeposit=True)
    l1("spotDeploy", registerSpot=dict(tokens=[1, 0]))
    l1("spotDeploy", registerToken2=dict(spec=dict(name="TEST", szDecimals=2, weiDecimals=8),
                                         maxGas=100, fullName="Test Token"))
    l1("spotDeploy", userGenesis=dict(token=1, userAndWei=[[user, "10"]], existingTokenAndWei=[]))
    l1("spotDeploy", enableFreezePrivilege=dict(token=1))
    l1("spotDeploy", freezeUser=dict(token=1, user=destination, freeze=True))
    l1("spotDeploy", revokeFreezePrivilege=dict(token=1))
    l1("spotDeploy", enableQuoteToken=dict(token=1))
    l1("spotDeploy", genesis=dict(token=1, maxSupply="1000000"))
    l1("spotDeploy", registerHyperliquidity=dict(spot=0, startPx="1", orderSz="10", nOrders=10))
    l1("spotDeploy", setDeployerTradingFeeShare=dict(token=1, share="0.1"))
    l1("perpDeploy", setOracle=dict(dex="xyz", oraclePxs=[], markPxs=[], externalPerpPxs=[]))
    l1("perpDeploy", registerAsset=dict(dex="xyz", maxGas=100, schema=None,
        assetRequest=dict(coin="xyz:XYZ", szDecimals=3, oraclePx="10", marginTableId=1, onlyIsolated=True)))
    l1("CSignerAction", unjailSelf=None)
    l1("CSignerAction", jailSelf=None)
    l1("CValidatorAction", unregister=None)
    profile = dict(node_ip={"Ip": "127.0.0.1"}, name="test", description="offline",
                   delegations_disabled=False, commission_bps=100, signer=destination)
    l1("CValidatorAction", register=dict(profile=profile, unjailed=True, initial_wei=100))
    l1("CValidatorAction", changeProfile=dict(name="changed"))
    l1("gossipPriorityBid", slotId=1, ip="127.0.0.1", maxGas=2)
    l1("claimRewards")
    l1("validatorL1Stream", riskFreeRate="0.04")
    l1("authorizeAqav2Role", role="technical", token=0)
    for variant in ["splitOutcome", "mergeOutcome", "negateOutcome", "mergeQuestion"]:
        args = {"amount": "1"}
        if variant != "mergeQuestion":
            args["outcome"] = 1
        if variant in ("negateOutcome", "mergeQuestion"):
            args["question"] = 1
        l1("userOutcome", **{variant: args})
    typed("withdraw3", signing.sign_withdraw_from_bridge_action, destination=destination, amount="1")
    typed("spotSend", signing.sign_spot_transfer_action, destination=destination, amount="1", token=transfer["token"])
    typed("sendAsset", signing.sign_send_asset_action, **transfer)
    typed("usdClassTransfer", signing.sign_usd_class_transfer_action, amount="1", toPerp=True)
    assert len(info.post("/info", dict(type="userNonFundingLedgerUpdates", user=user, startTime=0))) >= 5
    evm_fields = [dict(name=k, type=t) for k, t in [
        ("hyperliquidChain", "string"), ("token", "string"), ("amount", "string"),
        ("sourceDex", "string"), ("destinationRecipient", "string"), ("addressEncoding", "string"),
        ("destinationChainId", "uint64"), ("gasLimit", "uint64"), ("data", "bytes"), ("nonce", "uint64")]]
    typed("sendToEvmWithData", lambda w, a, main: signing.sign_user_signed_action(
        w, a, evm_fields, "HyperliquidTransaction:SendToEvmWithData", main),
        token=transfer["token"], amount="1", sourceDex="spot", destinationRecipient=destination,
        addressEncoding="hex", destinationChainId=1, gasLimit=21000, data="0x")
    typed("userSetAbstraction", signing.sign_user_set_abstraction_action, user=user, abstraction="unifiedAccount")
    typed("userDexAbstraction", signing.sign_user_dex_abstraction_action, user=user, enabled=True)
    typed("approveBuilderFee", signing.sign_approve_builder_fee, builder=destination, maxFeeRate="0.01%")
    assert nonempty(info, "approvedBuilders") == destination
    assert info.post("/info", dict(type="maxBuilderFee", user=user, builder=destination)) == 10
    l1("cDeposit2", wei=200000000)
    for kind, name in [("cDeposit", "CDeposit"), ("cWithdraw", "CWithdraw")]:
        fields = [dict(name="hyperliquidChain", type="string"), dict(name="wei", type="uint64"),
                  dict(name="nonce", type="uint64")]
        typed(kind, lambda w, a, main: signing.sign_user_signed_action(
            w, a, fields, "HyperliquidTransaction:" + name, main), wei=100000000)
    typed("tokenDelegate", signing.sign_token_delegate_action, validator=destination,
          wei=100000000, isUndelegate=False)
    delegation = nonempty(info, "delegations")
    assert delegation["validator"] == destination and delegation["amount"] == "1.00000000"
    assert info.post("/info", dict(type="delegatorSummary", user=user))["delegated"] == "1.00000000"
    agent = Account.from_key(bytes([3])*32)
    typed("approveAgent", signing.sign_agent, agentAddress=agent.address.lower(), agentName="demo")
    active = nonempty(info, "extraAgents")
    assert active["address"] == agent.address.lower() and active["name"] == "demo"
    assert active["validUntil"] > last
    assert info.post("/exchange", signed(dict(type="noop"), agent))["status"] == "ok"
    typed("convertToMultiSigUser", signing.sign_convert_to_multi_sig_user_action,
          signers=json.dumps(dict(authorizedUsers=[destination], threshold=1)))
    assert info.post("/exchange", signed(dict(type="noop")))["status"] == "err"
    n = nonce()
    inner = dict(type="noop")
    sig = signing.sign_multi_sig_l1_action_payload(other, inner, False, None, n, None, user, user)
    assert ex.multi_sig(user, inner, [sig, sig], n)["status"] == "err"
    assert ex.multi_sig(user, inner, [sig], n)["status"] == "ok"
    n = nonce()
    inner = dict(type="usdSend", destination=destination, time=n, amount="1",
                 signatureChainId="0x66eee", hyperliquidChain="Testnet")
    sig = signing.sign_multi_sig_user_signed_action_payload(
        other, inner, False, signing.USD_SEND_SIGN_TYPES, "HyperliquidTransaction:UsdSend", user, user)
    assert ex.multi_sig(user, inner, [sig], n)["status"] == "ok"


def check(url):
    info = Info(url, skip_ws=True, perp_dexs=["", "xyz"])
    assert info.name_to_asset("xyz:XYZ") == 110000
    assert info.name_to_asset("HYPE/USDC") == 10000
    ex = Exchange(wallet, url)
    limit = {"limit": {"tif": "Gtc"}}
    first = ex.order("BTC", True, .01, 62000, limit)
    oid = first["response"]["data"]["statuses"][0]["resting"]["oid"]
    # 这里先记录非空订单，目录回放在撤单后再检查空列表。
    resting = nonempty(info, "openOrders")
    frontend = nonempty(info, "frontendOpenOrders")
    assert frontend["oid"] == oid and frontend["limitPx"] == resting["limitPx"]
    assert resting["oid"] == oid and resting["timestamp"] > 0
    assert (resting["limitPx"], resting["sz"]) == ("62000", "0.01"), resting
    mod = ex.modify_order(oid, "BTC", True, .02, 63000, limit)
    new_id = mod["response"]["data"]["statuses"][0]["resting"]["oid"]
    assert new_id != oid
    assert ex.cancel("BTC", new_id)["response"]["data"]["statuses"] == ["success"]
    assert info.open_orders(user) == []
    assert ex.update_leverage(4, "BTC")["status"] == "ok"
    assert ex.usd_transfer(1, other.address.lower())["status"] == "ok"
    assert ex.market_open("BTC", True, .01)["response"]["data"]["statuses"][0]["filled"]
    assert info.user_fills(user)[0]["coin"] == "BTC"
    for args in [dict(main=True), dict(key=other), dict(expiry=1)]:
        assert info.post("/exchange", signed({"type": "noop"}, **args))["status"] == "err"
    invalid = signed({"type": "noop"})
    invalid["signature"]["s"] = "0x0"
    assert info.post("/exchange", invalid)["status"] == "err"
    for path, data in [("/exchange", {}), ("/info-v3", {"type": "openOrders"})]:
        invalid_response = requests.post(url + path, json=data, timeout=3)
        assert invalid_response.status_code == 422, path
        assert invalid_response.text == "Failed to deserialize the JSON body into the target type", path
    assert info.post("/exchange-v5", signed({"type": "noop"}))["status"] == "ok"
    ws_suite(url, info)
    actions(info, ex)
    started = time.perf_counter()
    for _ in range(100):
        assert info.all_mids()["BTC"] == "65000"
    print("100 allMids requests (ms)", round((time.perf_counter()-started)*1000, 2))


def timeout(signum, frame):
    raise TimeoutError("SDK blackbox timed out or interrupted")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Python assertions disabled")
    parser = argparse.ArgumentParser()
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    contracts = Contracts(args.candidate)
    evidence = Evidence()
    signal.signal(signal.SIGALRM, timeout)
    signal.signal(signal.SIGTERM, timeout)
    signal.alarm(120)
    # SDK 的高层方法和手工签名请求都经由同一 HTTP 入口。
    sdk_post = API.post

    def checked_post(self, url_path, payload=None):
        def record(response, **kwargs):
            self.last_status = response.status_code
            if url_path == "/exchange" and response.ok:
                body = response.json()
                if body["status"] == "ok":
                    evidence.exchange(json.loads(response.request.body)["action"], body, response.status_code)

        self.session.hooks["response"].append(record)
        try:
            result = sdk_post(self, url_path, payload)
        finally:
            self.session.hooks["response"].remove(record)
        if url_path == "/exchange":
            if result["status"] == "ok":
                contracts.observe("exchange", payload["action"]["type"], result)
            else:
                assert result["status"] == "err" and isinstance(result["response"], str), result
        return result

    API.post = checked_post
    with server("gateway_all") as base:
        check(base)
    with server("gateway_exchange") as base:
        for path in ["/info", "/info-v3", "/ws"]:
            assert requests.request("GET" if path == "/ws" else "POST", base+path, timeout=3).status_code == 404
        for path in ["/exchange", "/exchange-v5"]:
            assert requests.post(base+path, json=signed({"type": "noop"}), timeout=3).json()["status"] == "ok"
    report = evidence.finish(contracts.seen)
    contracts.finish()
    if args.report:
        args.report.write_text(json.dumps(dict(result="PASS", **report), indent=2) + "\n")
    signal.alarm(0)
    print("SDK and frame tests passed")
