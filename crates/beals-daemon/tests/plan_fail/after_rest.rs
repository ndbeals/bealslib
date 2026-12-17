use beals_daemon::plan::{ms, secs};
use beals_daemon::stop_plan;

fn main() {
    let _plan = stop_plan! {
        limit: secs(4);
        ipc   (ms(500))                             => async {},
        rest  (ms(500), rest_of_limit, after [ipc]) => async {},
        store (ms(500), needs [rest])               => async {},
    };
}
