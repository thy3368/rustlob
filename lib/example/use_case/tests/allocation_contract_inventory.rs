use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const ROOT: &str = "src/use_case";

const REGISTRY: &[(&str, &str)] = &[
    ("funding/deposit_quote.rs", "DepositQuoteUseCase"),
    ("funding/withdraw_quote.rs", "WithdrawQuoteUseCase"),
    (
        "settlement/spot/freeze_4_order.rs",
        "Freeze4SpotOrderV2UseCase",
    ),
    (
        "settlement/spot/unfreeze_4_order.rs",
        "Freeze4SpotOrderV2UseCase",
    ),
    (
        "settlement/spot/unfreeze_and_pay_4_trade.rs",
        "UnFreeze4SpotOrderV2UseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/match_perp_order.rs",
        "MatchHyperliquidPerpOrderUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/place_perp_order.rs",
        "PlaceHyperliquidPerpOrderUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/schedule_cancel.rs",
        "ScheduleHyperliquidCancelUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/settle_perp_trade.rs",
        "SettleHyperliquidPerpTradeUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/trigger_scheduled_cancel.rs",
        "TriggerScheduledCancelUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/update_perp_leverage.rs",
        "UpdateHyperliquidPerpLeverageUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/funding/settle_perp_funding.rs",
        "SettleHyperliquidPerpFundingUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/risk/perp_liquidation.rs",
        "PerpLiquidation",
    ),
    (
        "trading/spot/generate_spot_klines_from_historical_trades.rs",
        "GenerateSpotKlinesFromHistoricalTradesUseCase",
    ),
    (
        "trading/spot/v3/pipe_line/cancel_spot_order.rs",
        "CancelSpotOrderFsmV3UseCase",
    ),
    (
        "trading/spot/v3/pipe_line/place_spot_order_pipeline_v2.rs",
        "PlaceSpotOrderPipelineV2UseCase",
    ),
];

const ZERO_ALLOC_TESTS: &[(&str, &str)] = &[
    ("funding/deposit_quote.rs", "DepositQuoteUseCase"),
    ("funding/withdraw_quote.rs", "WithdrawQuoteUseCase"),
    (
        "settlement/spot/freeze_4_order.rs",
        "Freeze4SpotOrderV2UseCase",
    ),
    (
        "settlement/spot/unfreeze_4_order.rs",
        "Freeze4SpotOrderV2UseCase",
    ),
    (
        "settlement/spot/unfreeze_and_pay_4_trade.rs",
        "UnFreeze4SpotOrderV2UseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/match_perp_order.rs",
        "MatchHyperliquidPerpOrderUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/place_perp_order.rs",
        "PlaceHyperliquidPerpOrderUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/schedule_cancel.rs",
        "ScheduleHyperliquidCancelUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/settle_perp_trade.rs",
        "SettleHyperliquidPerpTradeUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/trigger_scheduled_cancel.rs",
        "TriggerScheduledCancelUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/execution/update_perp_leverage.rs",
        "UpdateHyperliquidPerpLeverageUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/funding/settle_perp_funding.rs",
        "SettleHyperliquidPerpFundingUseCase",
    ),
    (
        "trading/derivatives/hyperliquid_perp/risk/perp_liquidation.rs",
        "PerpLiquidation",
    ),
    (
        "trading/spot/generate_spot_klines_from_historical_trades.rs",
        "GenerateSpotKlinesFromHistoricalTradesUseCase",
    ),
    (
        "trading/spot/v3/pipe_line/cancel_spot_order.rs",
        "CancelSpotOrderFsmV3UseCase",
    ),
    (
        "trading/spot/v3/pipe_line/place_spot_order_pipeline_v2.rs",
        "PlaceSpotOrderPipelineV2UseCase",
    ),
];

#[test]
fn every_production_kernel_has_a_zero_allocation_test() {
    assert_eq!(ZERO_ALLOC_TESTS.len(), REGISTRY.len());
    let tested = ZERO_ALLOC_TESTS.iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(
        tested.len(),
        ZERO_ALLOC_TESTS.len(),
        "zero allocation registry has duplicates"
    );
    let production = REGISTRY.iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(
        tested, production,
        "zero allocation tests drifted from production kernels"
    );
}

#[test]
fn every_production_use_case_v3_kernel_is_registered_once() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(ROOT);
    let mut files = Vec::new();
    collect_rust_files(&root, &mut files);
    let mut discovered = BTreeSet::new();
    for path in files {
        let source = fs::read_to_string(&path).expect("生产 use case 源文件应可读");
        let syntax = syn::parse_file(&source).expect("生产 use case 源文件应可解析");
        for item in syntax.items {
            let syn::Item::Impl(item_impl) = item else {
                continue;
            };
            let Some((_, trait_path, _)) = item_impl.trait_ else {
                continue;
            };
            if !trait_path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "UseCaseV3Kernel")
            {
                continue;
            }
            let syn::Type::Path(self_type) = item_impl.self_ty.as_ref() else {
                panic!("UseCaseV3Kernel 实现类型必须是命名路径: {}", path.display());
            };
            let type_name = self_type.path.segments.last().unwrap().ident.to_string();
            let relative = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert!(
                discovered.insert((relative, type_name)),
                "发现重复 UseCaseV3Kernel 实现"
            );
        }
    }

    let registered = REGISTRY
        .iter()
        .map(|(path, type_name)| ((*path).to_owned(), (*type_name).to_owned()))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        discovered, registered,
        "allocation-contract registry 与生产 kernel 不一致"
    );
}

fn collect_rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("use case 目录应可读") {
        let path = entry.expect("目录项应可读").path();
        if path.is_dir() {
            collect_rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}
