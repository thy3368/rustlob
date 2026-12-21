"""离线协议样例的结构检查。只在显式采集时输出候选基线。"""
import json
import re
from pathlib import Path

BASE = Path(__file__).with_name("contracts.json")
COUNTS = {"exchange": 49, "info": 63, "ws": 28}
DECIMAL = re.compile(r"-?[0-9]+(?:\.[0-9]+)?")
TAGS = {"status", "type", "side", "dir", "channel"}


def shape(value, key=""):
    if isinstance(value, dict):
        return {k: shape(v, k) for k, v in value.items()}
    if isinstance(value, list):
        items = [shape(v) for v in value]
        # 同构数组不固定长度，异构元组逐位置验证。
        return items[:1] if all(v == items[0] for v in items) else items
    if isinstance(value, str):
        if key in TAGS:
            return "=" + value
        if DECIMAL.fullmatch(value):
            return "decimal"
    return type(value).__name__


def validate(spec, value, path):
    if isinstance(spec, dict) and isinstance(value, dict):
        for key, child in spec.items():
            if key not in value:
                raise AssertionError(f"{path}.{key}: missing required field")
            validate(child, value[key], f"{path}.{key}")
        return
    if isinstance(spec, list) and isinstance(value, list):
        if len(spec) == 1 and value:
            for i, item in enumerate(value):
                validate(spec[0], item, f"{path}[{i}]")
            return
        if len(spec) == len(value):
            for i, (child, item) in enumerate(zip(spec, value)):
                validate(child, item, f"{path}[{i}]")
            return
    if isinstance(spec, str):
        if spec.startswith("=") and value == spec[1:]:
            return
        if spec == "decimal" and isinstance(value, str) and DECIMAL.fullmatch(value):
            return
        if spec == type(value).__name__:
            return
    raise AssertionError(f"{path}: expected {spec!r}, got {value!r}")


def coverage(group, expected, actual):
    missing = sorted(set(expected) - set(actual))
    extra = sorted(set(actual) - set(expected))
    if missing or extra or len(actual) != len(expected):
        raise AssertionError(f"{group}: missing={missing}, extra={extra}, count={len(actual)}/{len(expected)}")


class Contracts:
    def __init__(self, candidate=None):
        self.candidate = candidate
        self.expected = None if candidate else json.loads(BASE.read_text())
        self.seen = {group: {} for group in COUNTS}

    def observe(self, group, name, value):
        cases = self.seen[group].setdefault(name, [])
        index = len(cases)
        path = f"{group}.{name}[{index}]"
        if self.expected is not None:
            specs = self.expected[group].get(name, [])
            if index >= len(specs):
                raise AssertionError(f"{path}: unexpected case")
            validate(specs[index], value, path)
        cases.append(shape(value))

    def finish(self):
        for group, count in COUNTS.items():
            actual = self.seen[group]
            if self.expected is not None:
                expected = self.expected[group]
                coverage(group, expected, actual)
                for name, cases in expected.items():
                    if not cases or len(cases) != len(actual[name]):
                        raise AssertionError(f"{group}.{name}: missing case")
            if len(actual) != count:
                raise AssertionError(f"{group}: {len(actual)}/{count}")
            print(f"[PASS] {group} {count}/{count}")
        if self.candidate:
            with self.candidate.open("x") as output:
                json.dump(self.seen, output, sort_keys=True, indent=2)
                output.write("\n")
