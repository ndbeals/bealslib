use beals_daemon::plan::{ms, secs};
use beals_daemon::stop_plan;

fn main() {
    let _plan = stop_plan! {
        limit: secs(4);
        ipc     (ms(500))                               => async {},
        devices (ms(500), until secs(3), after [ipc])   => async {},
        audio   (ms(0), until secs(3), after [devices]) => async {},
        store   (secs(2), rest_of_limit, after [audio]) => async {},
    };
}
