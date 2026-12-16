mod profile {
    include!("performance_contract_profile.rs");
    pub fn run_example() {
        run_profile("latency");
    }
}
fn main() {
    profile::run_example();
}
