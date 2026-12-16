fn main() {
    println!(
        "cargo:rustc-env=SMP_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
}
