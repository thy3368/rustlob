use super::*;
#[test]
fn official_sdk_vectors() {
    assert_eq!(L1.lines().count(), 26);
    assert_eq!(USER.lines().count(), 20);
    for line in L1.lines().chain(USER.lines()) {
        check(line)
    }
}
#[test]
fn official_production_order() {
    let v: Vector = serde_json::from_str(L1.lines().next().unwrap()).unwrap();
    assert_eq!(
        hex::encode(signing::action_hash::compute(&v.request).unwrap()),
        "0fcbeda5ae3c4950a548021552a4fea2226858c4453571bf3f24ba017eac2908"
    );
}
