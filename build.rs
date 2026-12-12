fn main() {
    println!("cargo::rerun-if-changed=database");
    println!("cargo::rerun-if-changed=examples/reliability/migrations");
}
