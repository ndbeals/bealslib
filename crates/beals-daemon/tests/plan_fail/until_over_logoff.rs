use beals_daemon::plan::{ms, secs};
use beals_daemon::stop_plan;

fn main() {
    let _plan = stop_plan! {
        limit: secs(10);
        ipc     (ms(500))                             => async {},
        devices (ms(500), until secs(5), after [ipc]) => async {},
    };
}
