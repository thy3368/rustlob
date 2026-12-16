mod profile {
    include!("performance_contract_profile.rs");
    pub fn run_example() {
        run_profile("contention");
    }
}
fn main() {
    profile::run_example();
}
