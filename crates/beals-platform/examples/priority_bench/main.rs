//! Measures how Windows thread priorities, priority classes and MMCSS behave under load. The method and
//! results are in `docs/research/windows-thread-priorities.md`.
//!
//! Run it in release: `cargo run --release -p beals-platform --features priority --example priority_bench -- help`.
//! It loads the CPU for minutes to hours, and the desktop can stutter.

#[cfg(windows)]
mod bench;
#[cfg(windows)]
mod load;
#[cfg(windows)]
mod os;
#[cfg(windows)]
mod probe;
#[cfg(windows)]
mod spec;
#[cfg(windows)]
mod stats;
#[cfg(windows)]
mod summary;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    bench::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}
