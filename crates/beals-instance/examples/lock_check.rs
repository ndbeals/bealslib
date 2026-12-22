//! Looks at and takes a lock in a temp folder, to check by hand what one process sees of another's:
//! `cargo run -p beals-instance --example lock_check`, with `hold` to keep the lock until Enter.

use beals_instance::{Paths, acquire, probe};

fn main() -> std::io::Result<()> {
    let paths = Paths::for_dir(std::env::temp_dir().join("beals-lock-check"));
    println!("probe:   {:?}", probe(&paths, "check"));
    std::fs::create_dir_all(&paths.instance_dir)?;
    let lock = acquire(&paths, "check");
    println!("acquire: {:?}", lock.as_ref().map(|_| "taken"));
    if lock.is_ok() && std::env::args().nth(1).as_deref() == Some("hold") {
        println!("holding it until Enter");
        std::io::stdin().read_line(&mut String::new())?;
    }
    Ok(())
}
