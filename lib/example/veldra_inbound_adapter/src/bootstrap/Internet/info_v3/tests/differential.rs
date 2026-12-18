use serde_json::{Value, json};

use super::super::{FixtureProvider, InfoError, InfoQueryService, InfoRequestV3};

// 固定种子。按实测协议等价类生成新输入，独立计算期望状态和固定响应。
#[test]
fn hundred_thousand_offline_cases() {
    let service = InfoQueryService(FixtureProvider);
    let mut seed = 0x17e8_2645_58ab_31cbu64;
    for i in 0..100_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let user = format!("0x{seed:040x}");
        let unknown = json!({"status":"unknownOid"});
        let (q, status, expected) = match i % 10 {
            0 => (
                json!({"type":"orderStatus","user":user,"oid":seed}),
                200,
                unknown,
            ),
            1 => (
                json!({"type":"orderStatus","user":user,"oid":format!("0x{seed:032x}")}),
                200,
                unknown,
            ),
            2 => (
                json!({"type":"orderStatus","user":user,"oid":format!("{seed:x}")}),
                422,
                Value::Null,
            ),
            3 => (
                json!({"type":"openOrders","user":format!("{seed:x}")}),
                422,
                Value::Null,
            ),
            4 => (
                json!({"type":"userFillsByTime","user":user,"startTime":seed,"endTime":seed/2,"aggregateByTime":seed&1==1}),
                200,
                json!([]),
            ),
            5 => (
                json!({"type":"userRole","user":user,"unknown":seed}),
                200,
                json!({"role":"missing"}),
            ),
            6 => (
                json!({"type":"l2Book","coin":format!("missing{seed}")}),
                500,
                Value::Null,
            ),
            7 => (
                json!({"type":"allMids","dex":format!("missing{seed}")}),
                200,
                Value::Null,
            ),
            8 => (json!({"type":format!("unknown{seed}")}), 422, Value::Null),
            _ => (
                json!({"type":"userFunding","user":user,"startTime":-(seed as i128%1000000+1) as i64}),
                422,
                Value::Null,
            ),
        };
        let result = serde_json::from_value::<InfoRequestV3>(q)
            .map_err(|_| InfoError::Invalid)
            .and_then(|req| service.query(req));
        match result {
            Ok(res) => {
                assert_eq!(status, 200);
                assert_eq!(serde_json::from_slice::<Value>(&res.0).unwrap(), expected);
            }
            Err(e) => {
                use actix_web::ResponseError;
                assert_eq!(e.status_code().as_u16(), status);
            }
        }
    }
}
