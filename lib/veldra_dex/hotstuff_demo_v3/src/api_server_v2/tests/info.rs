use example_outbound_adapter::database::State4BuildBlock;

use super::*;
pub(super) fn assert_trade(state: &State4BuildBlock) -> crate::Result<()> {
    use crate::api_server_v2::info::{account, market};
    let recent = market::query(state, "recentTrades", &json!({}))?;
    assert_eq!(recent.as_array().map(Vec::len), Some(1));
    let time = recent[0]["time"].as_u64().ok_or("trade time")?;
    let candle = market::query(
        state,
        "candleSnapshot",
        &json!({"req":{"interval":"1m","startTime":time,"endTime":time}}),
    )?;
    assert_eq!(candle[0]["c"], "100");
    assert_eq!(candle[0]["v"], "1");
    assert_eq!(
        account::fills(state, &json!({"startTime":time+1}), true)?,
        json!([])
    );
    assert_eq!(
        account::fills(state, &json!({"startTime":time}), true)?[0]["tid"],
        recent[0]["tid"]
    );
    assert_eq!(market::query(state, "allMids", &json!({}))?["@0"], "100");
    Ok(())
}
