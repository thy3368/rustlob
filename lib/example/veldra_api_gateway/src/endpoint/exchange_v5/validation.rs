use serde_json::Value;

use crate::endpoint::{INVALID, address};
fn cloid(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.len() == 34 && s.starts_with("0x") && s[2..].bytes().all(|b| b.is_ascii_hexdigit())
    })
}
fn order(v: &Value) -> bool {
    v["a"].is_u64()
        && v["b"].is_boolean()
        && v["p"].is_string()
        && v["s"].is_string()
        && v["r"].is_boolean()
        && (v["c"].is_null() || cloid(&v["c"]))
        && (matches!(
            v["t"]["limit"]["tif"].as_str(),
            Some("Gtc" | "Ioc" | "Alo" | "FrontendMarket")
        ) || (v["t"]["trigger"]["isMarket"].is_boolean()
            && v["t"]["trigger"]["triggerPx"].is_string()
            && matches!(v["t"]["trigger"]["tpsl"].as_str(), Some("tp" | "sl"))))
}
fn modify(v: &Value) -> bool {
    (v["oid"].is_u64() || cloid(&v["oid"])) && order(&v["order"])
}
fn batch(v: &Value, test: fn(&Value) -> bool) -> bool {
    v.as_array()
        .is_some_and(|xs| !xs.is_empty() && xs.len() <= 1000 && xs.iter().all(test))
}
pub fn validate(a: &Value) -> Result<(), &'static str> {
    let kind = a["type"].as_str().ok_or(INVALID)?;
    let valid = match kind {
        "order" => {
            batch(&a["orders"], order)
                && matches!(
                    a["grouping"].as_str(),
                    Some("na" | "normalTpsl" | "positionTpsl")
                )
        }
        "cancel" => batch(&a["cancels"], |v| v["a"].is_u64() && v["o"].is_u64()),
        "cancelByCloid" => batch(&a["cancels"], |v| v["asset"].is_u64() && cloid(&v["cloid"])),
        "modify" => modify(a),
        "batchModify" => batch(&a["modifies"], modify),
        "scheduleCancel" => a["time"].is_null() || a["time"].is_u64(),
        "twapOrder" => {
            let t = &a["twap"];
            t["a"].is_u64()
                && t["b"].is_boolean()
                && t["s"].is_string()
                && t["r"].is_boolean()
                && t["m"].is_u64()
                && t["t"].is_boolean()
        }
        "twapCancel" => a["a"].is_u64() && a["t"].is_u64(),
        "trailingStop" => {
            a["asset"].is_u64()
                && a["isBuy"].is_boolean()
                && a["sz"].is_string()
                && a["reduceOnly"].is_boolean()
                && a["retracement"].is_object()
        }
        "updateLeverage" => {
            a["asset"].is_u64() && a["leverage"].is_u64() && a["isCross"].is_boolean()
        }
        "updateIsolatedMargin" => {
            a["asset"].is_u64() && a["isBuy"].is_boolean() && a["ntli"].is_i64()
        }
        "topUpIsolatedOnlyMargin" => a["asset"].is_u64() && a["leverage"].is_number(),
        "noop" | "agentEnableDexAbstraction" | "claimRewards" => true,
        "createSubAccount" => a["name"].is_string(),
        "setReferrer" => a["code"].is_string(),
        "vaultTransfer" => {
            a["vaultAddress"].as_str().is_some_and(address)
                && a["isDeposit"].is_boolean()
                && a["usd"].is_u64()
        }
        "hip3LiquidatorTransfer" => {
            a["dex"].is_string() && a["ntl"].is_number() && a["isDeposit"].is_boolean()
        }
        "subAccountTransfer" | "subAccountSpotTransfer" => {
            a["subAccountUser"].as_str().is_some_and(address)
                && a["isDeposit"].is_boolean()
                && if kind == "subAccountTransfer" {
                    a["usd"].is_u64()
                } else {
                    a["amount"].is_string() && a["token"].is_string()
                }
        }
        "agentSendAsset" => {
            a["destination"].as_str().is_some_and(address)
                && a["token"].is_string()
                && a["amount"].is_string()
        }
        "cDeposit2" => a["wei"].is_u64(),
        "reserveRequestWeight" => a["weight"].is_u64(),
        "agentSetAbstraction" => matches!(a["abstraction"].as_str(), Some("i" | "u" | "p")),
        "evmUserModify" => a["usingBigBlocks"].is_boolean(),
        "gossipPriorityBid" => a["slotId"].is_u64() && a["ip"].is_string() && a["maxGas"].is_u64(),
        "validatorL1Stream" => a["riskFreeRate"].is_string(),
        "authorizeAqav2Role" => {
            a["token"].is_u64() && matches!(a["role"].as_str(), Some("technical" | "treasury"))
        }
        "userOutcome" => {
            [
                "splitOutcome",
                "mergeOutcome",
                "mergeQuestion",
                "negateOutcome",
            ]
            .iter()
            .filter(|k| a[**k].is_object())
            .count()
                == 1
        }
        "spotDeploy" | "perpDeploy" | "CSignerAction" | "CValidatorAction" => {
            a.as_object().is_some_and(|v| v.len() == 2)
        }
        "multiSig" => a["payload"].is_object() && a["signatures"].is_array(),
        _ => {
            super::signing::is_user(kind)
                && a["signatureChainId"].is_string()
                && a["hyperliquidChain"].is_string()
        }
    };
    valid.then_some(()).ok_or(INVALID)
}
