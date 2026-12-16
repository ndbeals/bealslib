use beals_daemon::plan::{ms, secs};
use beals_daemon::stop_plan;

fn main() {
    let _plan = stop_plan! {
        limit: secs(4);
        ipc (ms(100))              => async {},
        ipc (ms(100))              => async {},
    };
}
