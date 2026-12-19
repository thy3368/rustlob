#![expect(
    clippy::disallowed_types,
    reason = "离线协议层使用 JSON 编解码、Tokio 宏与同步内存状态，未进入撮合热路径"
)]
pub(crate) mod compression;
mod error;
mod event;
mod post;
mod session;
mod subscription;
mod upgrade;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use crate::application::*;
use crate::{ExchangeV5, InfoV3};
#[derive(Clone)]
pub struct WsV2 {
    exchange: ExchangeV5,
    info: InfoV3,
    events: Arc<dyn EventSource>,
    limits: Arc<Mutex<HashMap<IpAddr, subscription::Limits>>>,
}
impl WsV2 {
    pub fn new(
        e: Arc<dyn ExchangeExecutor>,
        i: Arc<dyn InfoProvider>,
        events: Arc<dyn EventSource>,
    ) -> Self {
        Self {
            exchange: ExchangeV5::new(e),
            info: InfoV3::new(i),
            events,
            limits: Default::default(),
        }
    }
}
