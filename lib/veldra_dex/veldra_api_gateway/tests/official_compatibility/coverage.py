"""对实际发送的请求及实际收到的响应计数，区分独立证据与本地回归。"""
import hashlib
import json
from pathlib import Path

from .compare import compare

ROOT = Path(__file__).parent
LIVE = {"info/" + name for name in ("allMids", "meta", "metaAndAssetCtxs", "spotMeta", "l2Book", "recentTrades")}
LIVE |= {"ws/" + name for name in ("l2Book", "trades", "bbo", "allMids", "subscribe", "unsubscribe")}
DOC = {"exchange/" + name for name in ("resting", "filled", "error", "cancel")}
EMPTY_EVIDENCE = {"info/" + name for name in ("userTwapSliceFills", "userVaultEquities", "delegatorHistory", "delegatorRewards",
                                                    "perpsAtOpenInterestCap", "outcomeTemplates")}


def scenario(action, result):
    kind = action["type"]
    if kind == "scheduleCancel":
        return "set" if "time" in action else "clear"
    if kind == "multiSig":
        return action["payload"]["action"]["type"]
    if kind == "order":
        orders = action["orders"]
        statuses = result["response"]["data"]["statuses"]
        if len(statuses) != len(orders):
            raise AssertionError("order: status count differs from request")
        if len(orders) > 1:
            return "batch"
        rule = orders[0]["t"]
        if "trigger" in rule:
            return "trigger." + rule["trigger"]["tpsl"]
        return rule["limit"]["tif"] + "." + next(iter(statuses[0]))
    keys = set(action) - {"type"}
    if len(keys) != 1:
        raise AssertionError(f"{kind}: expected one child action, got {keys}")
    return keys.pop()


class Evidence:
    def __init__(self):
        self.plan = json.loads((ROOT / "manifest.json").read_text())
        self.samples = {}
        self.checked = set()
        self.observed = {}
        self.stateful = set()
        self.empty = set()
        if set(self.plan["fixtures"]) != LIVE | DOC | EMPTY_EVIDENCE:
            raise AssertionError("official evidence inventory changed")
        for key, checksum in self.plan["fixtures"].items():
            raw = (ROOT / "fixtures" / (key + ".json")).read_bytes()
            if hashlib.sha256(raw).hexdigest() != checksum:
                raise AssertionError(f"{key}: fixture digest mismatch")
            self.samples[key] = json.loads(raw)

    def check(self, key, request, body, status):
        sample = self.samples[key]
        if request != sample["request"] or status != sample["status"]:
            raise AssertionError(f"{key}: unexpected request/status {request} {status}")
        compare(sample["response"], body, key)
        self.checked.add(key)

    def exchange(self, action, result, status):
        kind = action["type"]
        if kind in self.plan["variants"] or kind in self.plan["scenarios"]:
            label = scenario(action, result)
            self.observed.setdefault(kind, []).append(label)
            if kind == "order" and "." in label and not label.startswith("trigger."):
                self.check("exchange/" + label.split(".")[1], {"type": kind}, result, status)
        if kind == "cancel":
            self.check("exchange/cancel", {"type": kind}, result, status)

    def info(self, request, body, status):
        key = "info/" + request["type"]
        if key in LIVE:
            self.check(key, request, body, status)
        if body == []:
            self.empty.add(request["type"])
        elif key in EMPTY_EVIDENCE:
            compare(self.samples[key]["response"], body, key)

    def ws(self, name, request, body):
        key = "ws/" + name
        if key in LIVE:
            self.check(key, request, body, 101)

    def finish(self, seen):
        variants = self.plan["variants"]
        for name, expected in {**variants, **self.plan["scenarios"]}.items():
            actual = self.observed.get(name, [])
            if actual != expected:
                raise AssertionError(f"{name}: expected {expected}, got {actual}")
        nested = {f"{k}.{v}" for k in variants for v in self.observed[k]}
        if len(nested) != 21:
            raise AssertionError(f"nested variants: {len(nested)}/21")
        if self.checked != LIVE | DOC:
            raise AssertionError(f"missing official cases: {(LIVE | DOC) - self.checked}")
        if self.stateful != set(self.plan["stateful"]) or len(self.stateful) != 5:
            raise AssertionError(f"non-empty scenarios: {self.stateful}")
        if not self.stateful <= self.empty:
            raise AssertionError(f"missing empty cases: {self.stateful - self.empty}")
        empty = {"info/" + k for k in self.empty - self.stateful}
        inventory = {g + "/" + k for g, cases in seen.items() for k in cases}
        # 文档证明具体成功/失败结构，不能据此宣称整个 action 已经核实。
        documented = {"exchange/order", "exchange/cancel"}
        report = dict(VERIFIED=sorted(LIVE), DOCUMENTED=sorted(DOC),
                      EMPTY_ONLY=sorted(empty & EMPTY_EVIDENCE),
                      UNVERIFIED=sorted(inventory - LIVE - documented - (empty & EMPTY_EVIDENCE)),
                      empty_without_evidence=sorted(empty - EMPTY_EVIDENCE),
                      known_differences={"info/validatorStats": "2026-12-21 upstream HTTP 422, offline HTTP 200 []"},
                      scenarios={k: v for k, v in self.observed.items() if k not in variants},
                      nested=sorted(nested), stateful=sorted(self.stateful),
                      local={k: len(v) for k, v in seen.items()})
        print("[PASS] Nested variants 21/21, stateful queries 5/5")
        for label in ("VERIFIED", "DOCUMENTED", "EMPTY_ONLY", "UNVERIFIED"):
            print(label, len(report[label]))
        return report
