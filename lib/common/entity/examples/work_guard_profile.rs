mod profile {
    include!("performance_contract_profile.rs");
    pub fn run_example() {
        run_profile("work");
    }
}
fn main() {
    profile::run_example();
}
