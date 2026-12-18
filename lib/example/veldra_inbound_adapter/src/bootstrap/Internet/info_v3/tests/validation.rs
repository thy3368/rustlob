use serde_json::json;

use super::super::{InfoError, InfoRequestV3};
#[test]
fn l2_grouping_domain() {
    for digits in [
        None,
        Some(0),
        Some(1),
        Some(2),
        Some(3),
        Some(4),
        Some(5),
        Some(6),
        Some(255),
    ] {
        for mantissa in [None, Some(0), Some(1), Some(2), Some(3), Some(5), Some(6)] {
            let req = InfoRequestV3::L2Book {
                coin: "BTC".into(),
                n_sig_figs: digits,
                mantissa,
            };
            let allowed = match mantissa {
                None => matches!(digits, None | Some(2 | 3 | 4 | 5)),
                Some(m) => digits == Some(5) && [1, 2, 5].contains(&m),
            };
            assert_eq!(
                req.validate(),
                if allowed {
                    Ok(())
                } else {
                    Err(InfoError::Unavailable)
                }
            );
        }
    }
}
#[test]
fn candle_intervals_are_case_sensitive() {
    for interval in [
        "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "8h", "12h", "1d", "3d", "1w", "1M",
        "1H", "2m", "",
    ] {
        let req: InfoRequestV3 = serde_json::from_value(
            json!({"type":"candleSnapshot","req":{"coin":"BTC","interval":interval,"startTime":0}}),
        )
        .unwrap();
        assert_eq!(
            req.validate().is_ok(),
            !matches!(interval, "1H" | "2m" | "")
        );
    }
}
#[actix_web::test]
async fn protocol_errors() {
    use actix_web::{App, test};
    let app = test::init_service(App::new().configure(super::super::configure)).await;
    for (mime, body, status, error) in [
        ("text/plain", "{}", 415, InfoError::Media),
        ("application/json", "{", 400, InfoError::Syntax),
        ("application/json", "{}", 422, InfoError::Invalid),
    ] {
        let req = test::TestRequest::post()
            .uri("/info")
            .insert_header(("Content-Type", mime))
            .set_payload(body)
            .to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(response.status().as_u16(), status);
        assert_eq!(test::read_body(response).await, error.to_string());
    }
}
#[test]
fn legacy_abstraction_rejected_before_provider() {
    let req: InfoRequestV3 = serde_json::from_value(
        json!({"type":"userDexAbstraction","user":"0x0000000000000000000000000000000000000000"}),
    )
    .unwrap();
    assert_eq!(req.validate(), Err(InfoError::Invalid));
}
