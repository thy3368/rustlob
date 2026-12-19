use std::hint::black_box;
use std::sync::Barrier;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;
#[repr(align(128))]
struct Padded(AtomicU64);
#[repr(align(128))]
struct Adjacent([AtomicU64; 2]);
fn run(counters: [&AtomicU64; 2]) -> u128 {
    let start = Barrier::new(3);
    std::thread::scope(|scope| {
        let barrier = &start;
        let workers = counters.map(|counter| {
            scope.spawn(move || {
                barrier.wait();
                for _ in 0..5_000_000 {
                    black_box(counter).fetch_add(1, Relaxed);
                }
            })
        });
        let timer = Instant::now();
        start.wait();
        for worker in workers {
            worker.join().unwrap();
        }
        timer.elapsed().as_nanos()
    })
}
fn main() {
    let adjacent = Adjacent([AtomicU64::new(0), AtomicU64::new(0)]);
    let padded = [Padded(AtomicU64::new(0)), Padded(AtomicU64::new(0))];
    for round in 0..10 {
        let packed = || run([&adjacent.0[0], &adjacent.0[1]]);
        let separated = || run([&padded[0].0, &padded[1].0]);
        let (packed_ns, padded_ns) = if round % 2 == 0 {
            (packed(), separated())
        } else {
            let padded_ns = separated();
            (packed(), padded_ns)
        };
        println!(
            "{{\"round\":{round},\"updates\":10000000,\"packed_ns\":{packed_ns},\"padded_ns\":{padded_ns}}}"
        );
    }
}
