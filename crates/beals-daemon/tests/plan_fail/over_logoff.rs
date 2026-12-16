use beals_daemon::plan::secs;
use beals_daemon::stop_plan;

fn main() {
    let _plan = stop_plan! {
        limit: secs(10);
        ipc   (secs(3))              => async {},
        store (secs(2), after [ipc]) => async {},
    };
}
