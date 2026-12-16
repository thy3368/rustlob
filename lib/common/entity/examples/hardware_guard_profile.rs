use entity::harness::hardware_guard::HardwareProbe;
fn main() {
    let mut probe = match HardwareProbe::open() {
        Ok(probe) => probe,
        Err(error) => {
            println!("hardware={error}");
            return;
        }
    };
    match probe.measure(|| {
        let mut value = 0u64;
        for i in 0..100_000 {
            value = value.wrapping_add(std::hint::black_box(i));
        }
        std::hint::black_box(value)
    }) {
        Ok((_, stats)) => println!(
            "{stats:?} ipc={:?} multiplexed={}",
            stats.ipc(),
            stats.multiplexed()
        ),
        Err(error) => println!("hardware={error}"),
    }
}
