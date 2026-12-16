use std::cell::Cell;
thread_local! {
    static DEPTH: Cell<u64> = const { Cell::new(0) };
    static PEAK: Cell<u64> = const { Cell::new(0) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}
pub struct StackProbe;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackStats {
    pub max_depth: u64,
}
impl StackProbe {
    pub fn measure<T>(run: impl FnOnce() -> T) -> (T, StackStats) {
        struct Scope {
            active: bool,
            previous: u64,
        }
        impl Drop for Scope {
            fn drop(&mut self) {
                let inner = PEAK.get();
                PEAK.set(if self.active {
                    self.previous.max(inner)
                } else {
                    self.previous
                });
                ACTIVE.set(self.active);
            }
        }
        let baseline = DEPTH.get();
        let scope = Scope {
            active: ACTIVE.replace(true),
            previous: PEAK.replace(baseline),
        };
        let result = run();
        let max_depth = PEAK.get().saturating_sub(baseline);
        drop(scope);
        (result, StackStats { max_depth })
    }
    pub fn frame<T>(run: impl FnOnce() -> T) -> T {
        if !ACTIVE.get() {
            return run();
        }
        struct Frame(u64);
        impl Drop for Frame {
            fn drop(&mut self) {
                DEPTH.set(self.0);
            }
        }
        let depth = DEPTH.get().saturating_add(1);
        let frame = Frame(DEPTH.replace(depth));
        PEAK.set(PEAK.get().max(depth));
        let result = run();
        drop(frame);
        result
    }
}
