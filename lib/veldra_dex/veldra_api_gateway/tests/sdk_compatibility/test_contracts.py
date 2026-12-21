"""门禁自身的回归测试，不写基线。"""
import json
import unittest
import sys
from pathlib import Path

from contracts import BASE, COUNTS, Contracts, coverage, validate


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from official_compatibility.coverage import Evidence, scenario
from official_compatibility.compare import compare


class ContractTests(unittest.TestCase):
    def test_catalog(self):
        baseline = json.loads(BASE.read_text())
        for group, count in COUNTS.items():
            self.assertEqual(len(baseline[group]), count)
        fixtures = Path(__file__).resolve().parents[2] / "fixtures"
        for group, file in [("info", "queries"), ("ws", "subscriptions")]:
            rows = json.loads((fixtures / group / (file + ".json")).read_text())
            coverage(group, baseline[group], [row["type"] for row in rows])
        self.assertEqual(len(json.loads((fixtures / "exchange/sdk.json").read_text())), 6)

    def test_official_evidence_is_independent(self):
        evidence = Evidence()
        for key, sample in evidence.samples.items():
            compare(sample["response"], sample["response"], key)
        # 即使本地合约认可错误类型，官方样例仍应拒绝。
        validate({"BTC": "int"}, {"BTC": 1}, "local")
        with self.assertRaisesRegex(AssertionError, "BTC"):
            evidence.info({"type": "allMids"}, {"BTC": 1}, 200)
        with self.assertRaisesRegex(AssertionError, "status"):
            evidence.info({"type": "allMids"}, {"BTC": "1"}, 201)
        with self.assertRaisesRegex(AssertionError, "missing required field"):
            evidence.ws("subscribe", evidence.samples["ws/subscribe"]["request"],
                        {"channel": "subscriptionResponse", "data": {}})
        evidence.info({"type": "allMids"}, {"BTC": "1.01", "ETH": "12"}, 200)

    def test_repeated_variant_and_missing_evidence(self):
        evidence = Evidence()
        action = {"type": "userOutcome", "splitOutcome": {"amount": "1", "outcome": 1}}
        for _ in range(4):
            evidence.exchange(action, {}, 200)
        with self.assertRaisesRegex(AssertionError, "userOutcome"):
            evidence.finish({})
        evidence.observed = {**evidence.plan["variants"], **evidence.plan["scenarios"]}
        with self.assertRaisesRegex(AssertionError, "missing official"):
            evidence.finish({})
        with self.assertRaisesRegex(AssertionError, "one child"):
            scenario(dict(action, mergeOutcome={}), {})

    def test_missing_deploy_variant_and_order_cardinality(self):
        evidence = Evidence()
        evidence.observed = {**evidence.plan["variants"], **evidence.plan["scenarios"]}
        evidence.observed["spotDeploy"] = evidence.observed["spotDeploy"][:-1]
        with self.assertRaisesRegex(AssertionError, "spotDeploy"):
            evidence.finish({})
        with self.assertRaisesRegex(AssertionError, "status count"):
            scenario({"type": "order", "orders": [{}, {}]},
                     {"response": {"data": {"statuses": ["success"]}}})

    def test_official_book_and_order_fields(self):
        evidence = Evidence()
        book = evidence.samples["ws/l2Book"]["response"]
        actual = json.loads(json.dumps(book))
        actual["data"]["levels"].pop()
        with self.assertRaisesRegex(AssertionError, "levels"):
            compare(book, actual, "ws/l2Book")
        order = evidence.samples["exchange/resting"]["response"]
        actual = json.loads(json.dumps(order))
        del actual["response"]["data"]["statuses"][0]["resting"]["oid"]
        with self.assertRaisesRegex(AssertionError, "oid"):
            compare(order, actual, "exchange/resting")

    def test_nonempty_required(self):
        baseline = json.loads(BASE.read_text())
        for name in Evidence().plan["stateful"]:
            cases = baseline["info"][name]
            self.assertIn([], cases)
            spec, = [s for s in cases if s]
            with self.assertRaises(AssertionError):
                validate(spec, [], name)
            with self.assertRaises(AssertionError):
                validate(spec, [{}], name)

    def test_missing_action_and_duplicate_query(self):
        with self.assertRaisesRegex(AssertionError, "order"):
            coverage("exchange", ["order", "cancel"], ["cancel"])
        with self.assertRaisesRegex(AssertionError, "meta"):
            coverage("info", ["meta", "allMids"], ["allMids", "allMids"])

    def test_wire_regressions(self):
        spec = {"levels": [[{"px": "decimal", "n": "int"}]]}
        validate(spec, {"levels": [[{"px": "1.00", "n": 1, "extra": True}]]}, "book")
        for row in [{"price": "1", "n": 1}, {"px": 1, "n": 1},
                    {"px": "1e5", "n": 1}, {"px": "1", "n": True}]:
            with self.assertRaisesRegex(AssertionError, "book.levels"):
                validate(spec, {"levels": [[row]]}, "book")
        with self.assertRaisesRegex(AssertionError, "channel"):
            Contracts().observe("ws", "allMids", {"channel": "bad", "data": {}})
        with self.assertRaisesRegex(AssertionError, "BTC"):
            Contracts().observe("info", "allMids", {"@0": "1", "BTC": 65000, "ETH": "2"})


if __name__ == "__main__":
    unittest.main()
