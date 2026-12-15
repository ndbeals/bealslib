use beals_daemon::plan::{ms, secs};
use beals_daemon::stop_plan;

fn main() {
    let _plan = stop_plan! {
        limit: secs(4);
        start (ms(100))                    => async {},
        a     (ms(100), after [start, c])  => async {},
        b     (ms(100), needs [a])         => async {},
        c     (ms(100), after [b])         => async {},
    };
}
