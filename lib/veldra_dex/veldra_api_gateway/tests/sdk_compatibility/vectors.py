"""离线生成公开测试向量。仅使用测试密钥。"""
from pathlib import Path
import argparse
import json
import msgpack
from eth_account import Account
from eth_account.messages import encode_typed_data
from hyperliquid.utils import signing as sdk

wallet = Account.from_key(bytes([1]) * 32)
nonce = 1767225600123
vectors = []
for main in (False, True):
    for vault, expiry in [(None, None), ("0x" + "12" * 20, nonce + 5000)]:
        action = dict(type="order", orders=[dict(a=0, b=True, p="63000", s="0.01",
                      r=False, t={"limit": {"tif": "Gtc"}})], grouping="na")
        h = sdk.action_hash(action, vault, nonce, expiry)
        data = sdk.l1_payload(sdk.construct_phantom_agent(h, main))
        signature = sdk.sign_l1_action(wallet, action, vault, nonce, expiry, main)
        digest = wallet.sign_message(encode_typed_data(full_message=data)).message_hash
        vectors.append(dict(main=main, action=action, nonce=nonce, signature=signature,
                            vaultAddress=vault, expiresAfter=expiry, actionHash=h.hex(),
                            msgpack=msgpack.packb(action).hex(), digest=digest.hex(),
                            signer=wallet.address.lower()))
    action = dict(type="usdSend", destination="0x" + "23" * 20, amount="2", time=nonce)
    signature = sdk.sign_usd_transfer_action(wallet, action, main)
    data = sdk.user_signed_payload("HyperliquidTransaction:UsdSend", sdk.USD_SEND_SIGN_TYPES, action)
    digest = wallet.sign_message(encode_typed_data(full_message=data)).message_hash
    vectors.append(dict(main=main, action=action, nonce=nonce, signature=signature,
                        digest=digest.hex(), signer=wallet.address.lower()))
parser = argparse.ArgumentParser()
parser.add_argument("output", type=Path)
with parser.parse_args().output.open("x") as output:
    output.write(json.dumps(vectors, indent=2) + "\n")
