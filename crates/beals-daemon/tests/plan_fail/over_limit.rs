use beals_daemon::plan::{ms, secs};
use beals_daemon::stop_plan;

fn main() {
    let _plan = stop_plan! {
        limit: secs(4);
        ipc   (ms(3000))                         => async {},
        hid   (ms(500), after [ipc])             => async {},
        audio (ms(300), after [ipc])             => async {},
        store (secs(2), after [ipc, hid, audio]) => async {},
    };
}
