use beals_daemon::plan::{ms, secs};
use beals_daemon::stop_plan;

fn main() {
    let _plan = stop_plan! {
        limit: secs(4);
        devices (ms(500), rest_of_limit, until secs(3)) => async {},
    };
}
