//! `main!` hands its `run` the parent trace and takes the variable out of the environment. Its own
//! harness, because the macro writes `main`; the test is a child run of this binary.

use std::process::{Command, ExitCode};

use beals_telemetry::{Parent, TRACEPARENT};

const NAME: &str = "main_takes_traceparent_out_of_the_environment";
const CHILD: &str = "BEALS_TAKE_TRACEPARENT_CHILD";
const VALUE: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";

beals_telemetry::main!(run);

fn run(parent: Parent) -> ExitCode {
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(parent.traceparent(), Some(VALUE));
        assert_eq!(std::env::var_os(TRACEPARENT), None);
        drop(parent); // `main!` passes it by value
        return ExitCode::SUCCESS;
    }
    // What nextest and `cargo test` ask of a harness: list the tests, or run them.
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--list") {
        if !args.iter().any(|a| a == "--ignored") {
            println!("{NAME}: test");
        }
        return ExitCode::SUCCESS;
    }
    let status = Command::new(std::env::current_exe().expect("this binary's path"))
        .env(TRACEPARENT, VALUE)
        .env(CHILD, "1")
        .status()
        .expect("the child runs");
    assert!(status.success(), "the child failed: {status}");
    ExitCode::SUCCESS
}
