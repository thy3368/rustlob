use bumpalo::Bump;
use entity::harness::alloc_guard::{self, AllocationProbe};
use entity::harness::arena_guard::{ArenaProbe, ArenaViolation};
use entity::harness::capacity_guard::CapacityProbe;
use entity::harness::contention_guard::ContentionProbe;
use entity::harness::copy_guard::CopyProbe;
use entity::harness::latency_guard::{LatencyConfig, LatencyProbe, LatencyStats};
use entity::harness::stack_guard::StackProbe;
use entity::harness::work_guard::{WorkBudget, WorkProbe, WorkStats};

#[global_allocator]
static ALLOCATOR: alloc_guard::Guard = alloc_guard::Guard;

#[test]
fn nested_counters_are_allocation_free_and_keep_business_error() {
    AllocationProbe::assert_installed();
    WorkProbe::reset().unwrap();
    let (((result, copy), contention), heap) = AllocationProbe::measure(|| {
        ContentionProbe::measure(|| {
            CopyProbe::measure(|| {
                WorkProbe::measure(|| {
                    WorkProbe::record_iteration();
                    let (result, inner) = WorkProbe::measure(|| {
                        assert!(WorkProbe::reset().is_err());
                        WorkProbe::record_iteration();
                        let (_, third) = WorkProbe::measure(WorkProbe::record_iteration);
                        assert_eq!(third.iterations, 1);
                        CopyProbe::record_copy(4);
                        ContentionProbe::record_cas_retry();
                        Err::<(), _>(42)
                    });
                    assert_eq!(inner.iterations, 2);
                    result
                })
            })
        })
    });
    let (result, work) = result;
    assert_eq!(result, Err(42));
    heap.check_zero_heap_activity().unwrap();
    assert_eq!(work.iterations, 3);
    assert_eq!((copy.copy_count, copy.copied_bytes), (1, 4));
    assert!(contention.check_zero_retries().is_err());
    assert!(work.check_max_iterations(2).is_err());
    work.check_max_iterations(3).unwrap();
    work.check_max_iterations(4).unwrap();
    work.check_budget(&WorkBudget {
        iterations: Some(3),
        ..WorkBudget::default()
    })
    .unwrap();
}

#[test]
fn panic_and_saturation_fail_safely() {
    WorkProbe::reset().unwrap();
    assert!(
        std::panic::catch_unwind(|| WorkProbe::measure(|| {
            WorkProbe::record_iteration();
            panic!("restore scope");
        }))
        .is_err()
    );
    WorkProbe::record_iteration();
    assert_eq!(WorkProbe::measure(|| ()).1, WorkStats::default());
    let (_, work) = WorkProbe::measure(|| {
        WorkProbe::add_iterations(u64::MAX - 1);
        WorkProbe::add_iterations(2);
        assert!(WorkProbe::measure(|| ()).1.check_max_iterations(0).is_err());
        assert_eq!(
            std::thread::spawn(|| WorkProbe::measure(|| ()).1)
                .join()
                .unwrap(),
            WorkStats::default()
        );
    });
    assert!(work.check_max_iterations(u64::MAX).is_err());
    WorkProbe::reset().unwrap();
}

#[test]
fn arena_growth_is_distinct_from_usage() {
    let mut arena = Bump::with_capacity(256);
    let (_, use_stats) = ArenaProbe::measure(&arena, || arena.alloc_slice_fill_copy(32, 9u8));
    assert_eq!(use_stats.consumed_bytes, Some(32));
    assert!(use_stats.check_max_consumed_bytes(31).is_err());
    use_stats.check_max_consumed_bytes(32).unwrap();
    use_stats.check_max_consumed_bytes(33).unwrap();
    use_stats.check_zero_growth().unwrap();
    let (_, growth) = ArenaProbe::measure(&arena, || arena.alloc_slice_fill_copy(16_384, 9u8));
    assert!(matches!(
        growth.check_zero_growth(),
        Err(ArenaViolation::Growth(_))
    ));
    assert_eq!(
        growth.check_max_consumed_bytes(usize::MAX),
        Err(ArenaViolation::ConsumptionUnavailable)
    );
    arena.reset();
    assert_eq!(ArenaProbe::measure(&arena, || ()).1.consumed_bytes, Some(0));
}

#[test]
fn capacity_checks_compare_final_state() {
    let mut buf = Vec::<u8>::with_capacity(4);
    let start = CapacityProbe::snapshot(&buf);
    buf.extend_from_slice(&[1, 2, 3, 4]);
    let full = CapacityProbe::snapshot(&buf).delta(start);
    full.check_zero_growth().unwrap();
    full.check_min_remaining(0).unwrap();
    assert!(full.check_min_remaining(1).is_err());
    buf.push(5);
    assert!(
        CapacityProbe::snapshot(&buf)
            .delta(start)
            .check_zero_growth()
            .is_err()
    );
}

#[test]
fn nearest_rank_batch_precision_and_partial_round() {
    assert!(LatencyStats::from_samples(&mut [], 1).is_err());
    let s = LatencyStats::from_samples(&mut [5, 1, 4, 3, 2], 32).unwrap();
    assert_eq!(
        (s.p50_ns, s.p99_ns, s.p9999_ns, s.batch_size),
        (3, 5, None, 32)
    );
    let mut samples = (1..=10_000).rev().collect::<Vec<_>>();
    let s = LatencyStats::from_samples(&mut samples, 1).unwrap();
    assert_eq!(s.p9999_ns, Some(9999));
    assert_eq!(s.tail_samples(9999, 10_000), Some(2));
    let mut latency = LatencyProbe::new(LatencyConfig {
        warmup: 0,
        samples: 4,
        batch_size: 2,
        rounds: 1,
    })
    .unwrap();
    let mut operations = 0;
    let error = latency
        .run(|| {
            operations += 1;
            if operations == 5 {
                Err("business failure")
            } else {
                Ok(())
            }
        })
        .unwrap_err();
    assert_eq!(
        (
            error.error,
            error.completed_samples,
            error.completed_operations
        ),
        ("business failure", 1, 3)
    );
}

#[test]
fn nested_stack_depth_uses_local_baseline() {
    let (inner, outer) = StackProbe::measure(|| {
        StackProbe::frame(|| {
            StackProbe::measure(|| StackProbe::frame(|| StackProbe::frame(|| ()))).1
        })
    });
    assert_eq!(inner.max_depth, 2);
    assert_eq!(outer.max_depth, 3);
}

#[cfg(feature = "work-contract")]
#[test]
fn v2_lookup_reports_exact_linear_scan_for_early_late_and_missing_keys() {
    use entity::{ReplayFieldChangeV2, ReplayableDomainEventV2};
    for count in [1, 10, 100, 1_000, 10_000, 100_000] {
        let arena = Bump::new();
        let mut event = ReplayableDomainEventV2::new_in(&arena, count, 0, 0, 0, 0, 0, 0);
        for i in 0..count {
            let name = ReplayFieldChangeV2::field_name_from_str(&i.to_string());
            event.add_field_change(ReplayFieldChangeV2::new(name, &[], b"hit", 0));
        }
        for i in [0, count / 2, count - 1, count] {
            let key = i.to_string();
            let (value, stats) = WorkProbe::measure(|| event.field_value(&key));
            assert_eq!(value, (i < count).then_some(b"hit".as_slice()));
            let visits = ((i + 1).min(count)) as u64;
            assert_eq!((stats.records_scanned, stats.comparisons), (visits, visits));
            stats.check_max_records_scanned(visits).unwrap();
            assert!(stats.check_max_records_scanned(visits - 1).is_err());
        }
    }
}

#[test]
fn every_work_metric_honors_its_own_budget() {
    let (_, stats) = WorkProbe::measure(|| {
        WorkProbe::record_iteration();
        WorkProbe::add_iterations(4);
    });
    assert_eq!(
        stats,
        WorkStats {
            iterations: 5,
            ..WorkStats::default()
        }
    );
    assert!(stats.check_max_iterations(4).is_err());
    stats.check_max_iterations(5).unwrap();
    stats.check_max_iterations(6).unwrap();
    assert!(
        stats
            .check_budget(&WorkBudget {
                iterations: Some(4),
                ..WorkBudget::default()
            })
            .is_err()
    );
    let (_, stats) = WorkProbe::measure(|| {
        WorkProbe::record_comparison();
        WorkProbe::add_comparisons(4);
    });
    assert_eq!(
        stats,
        WorkStats {
            comparisons: 5,
            ..WorkStats::default()
        }
    );
    assert!(stats.check_max_comparisons(4).is_err());
    stats.check_max_comparisons(5).unwrap();
    stats.check_max_comparisons(6).unwrap();
    assert!(
        stats
            .check_budget(&WorkBudget {
                comparisons: Some(4),
                ..WorkBudget::default()
            })
            .is_err()
    );
    let (_, stats) = WorkProbe::measure(|| {
        WorkProbe::record_node_visit();
        WorkProbe::add_nodes_visited(4);
    });
    assert_eq!(
        stats,
        WorkStats {
            nodes_visited: 5,
            ..WorkStats::default()
        }
    );
    assert!(stats.check_max_nodes_visited(4).is_err());
    stats.check_max_nodes_visited(5).unwrap();
    stats.check_max_nodes_visited(6).unwrap();
    assert!(
        stats
            .check_budget(&WorkBudget {
                nodes_visited: Some(4),
                ..WorkBudget::default()
            })
            .is_err()
    );
    let (_, stats) = WorkProbe::measure(|| {
        WorkProbe::record_level_visit();
        WorkProbe::add_levels_visited(4);
    });
    assert_eq!(
        stats,
        WorkStats {
            levels_visited: 5,
            ..WorkStats::default()
        }
    );
    assert!(stats.check_max_levels_visited(4).is_err());
    stats.check_max_levels_visited(5).unwrap();
    stats.check_max_levels_visited(6).unwrap();
    assert!(
        stats
            .check_budget(&WorkBudget {
                levels_visited: Some(4),
                ..WorkBudget::default()
            })
            .is_err()
    );
    let (_, stats) = WorkProbe::measure(|| {
        WorkProbe::record_record_scan();
        WorkProbe::add_records_scanned(4);
    });
    assert_eq!(
        stats,
        WorkStats {
            records_scanned: 5,
            ..WorkStats::default()
        }
    );
    assert!(stats.check_max_records_scanned(4).is_err());
    stats.check_max_records_scanned(5).unwrap();
    stats.check_max_records_scanned(6).unwrap();
    assert!(
        stats
            .check_budget(&WorkBudget {
                records_scanned: Some(4),
                ..WorkBudget::default()
            })
            .is_err()
    );
    let (_, stats) = WorkProbe::measure(|| {
        WorkProbe::record_field();
        WorkProbe::add_fields_processed(4);
    });
    assert_eq!(
        stats,
        WorkStats {
            fields_processed: 5,
            ..WorkStats::default()
        }
    );
    assert!(stats.check_max_fields_processed(4).is_err());
    stats.check_max_fields_processed(5).unwrap();
    stats.check_max_fields_processed(6).unwrap();
    assert!(
        stats
            .check_budget(&WorkBudget {
                fields_processed: Some(4),
                ..WorkBudget::default()
            })
            .is_err()
    );
    let (_, stats) = WorkProbe::measure(|| {
        WorkProbe::record_event();
        WorkProbe::add_events_processed(4);
    });
    assert_eq!(
        stats,
        WorkStats {
            events_processed: 5,
            ..WorkStats::default()
        }
    );
    assert!(stats.check_max_events_processed(4).is_err());
    stats.check_max_events_processed(5).unwrap();
    stats.check_max_events_processed(6).unwrap();
    assert!(
        stats
            .check_budget(&WorkBudget {
                events_processed: Some(4),
                ..WorkBudget::default()
            })
            .is_err()
    );
}
