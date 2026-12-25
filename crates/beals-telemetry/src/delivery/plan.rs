//! What a run does with the spool: send it, leave it alone or delete it.

use std::path::Path;

use super::{Delivery, HttpSender, Sending, is_nowhere, purge, warn};
use crate::options::Options;

/// Decided from the options alone: until [`Plan::carry_out`], nothing is made, opened or deleted.
pub(crate) enum Plan<'a> {
    /// Adds to the spool in this data folder, and sends it if this process drains.
    Send(&'a Delivery, &'a Path),
    /// Adds, sends and deletes nothing. With the reason, if the app meant to send.
    Leave(Option<&'static str>),
    /// Deletes what waits in the spool: nothing is sent, so nothing should wait.
    Delete(&'a Path),
}

impl<'a> Plan<'a> {
    /// `off`: telemetry is turned off for this run.
    pub(crate) fn of(options: &'a Options, off: bool) -> Plan<'a> {
        let (delivery, data_dir) = (options.delivery.as_ref(), options.data_dir.as_path());
        let sending = delivery.filter(|d| !off && is_https(d.endpoint.trim()));
        match sending {
            _ if is_nowhere(data_dir) => Plan::Leave(sending.map(|_| "there is no data folder")),
            Some(delivery) => {
                match HttpSender::new(&delivery.endpoint, &delivery.token).unusable() {
                    // Not deleted: a build with the right ones may share this folder.
                    Some(why) => Plan::Leave(Some(why)),
                    None => Plan::Send(delivery, data_dir),
                }
            }
            // Another build that can send may share this folder.
            None if delivery.is_some_and(|d| d.keep_unsent) => Plan::Leave(None),
            None => Plan::Delete(data_dir),
        }
    }

    /// Whether the run has a way to send, as far as can be said before the spool is opened.
    pub(crate) fn sends(&self) -> bool {
        matches!(self, Plan::Send(..))
    }

    /// Gives what the exporters need to send, or `None` if this run doesn't. What goes wrong is warned
    /// about, and the app goes on with local files only.
    pub(crate) fn carry_out(self) -> Option<Sending> {
        match self {
            Plan::Send(delivery, data_dir) => return Sending::open(delivery, data_dir),
            Plan::Leave(Some(why)) => warn(&format!("{why}, so nothing is sent")),
            Plan::Leave(None) => {}
            Plan::Delete(data_dir) => {
                if let Err(e) = purge(data_dir) {
                    warn(&format!("cannot clear the spool: {e}"));
                }
            }
        }
        None
    }
}

/// Whether `endpoint` starts with `https://`, the scheme in any case.
pub(crate) fn is_https(endpoint: &str) -> bool {
    endpoint
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::{Signal, Spool, WARNED};
    use super::*;

    const HTTPS: &str = "https://127.0.0.1:9";

    fn delivery(endpoint: &str, token: &str, keep_unsent: bool) -> Option<Delivery> {
        let mut delivery = Delivery::new(endpoint, token, false);
        delivery.keep_unsent = keep_unsent;
        delivery.install_id_key = Some("install.id");
        Some(delivery)
    }

    /// What a run did.
    #[derive(Debug, PartialEq)]
    enum Did {
        Send,
        Leave,
        Delete,
    }

    /// Carries out the plan where an earlier run left two batches, one of them refused. Gives what it
    /// did, and its warnings.
    fn run(off: bool, delivery: Option<Delivery>) -> (Did, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let spool = Spool::open(data_dir.join("spool"), 1 << 20).unwrap();
        for body in [b"a", b"b"] {
            spool.put(Signal::Logs, body).unwrap();
        }
        spool.reject(&spool.pending().unwrap().remove(0)).unwrap();
        let options = Options {
            delivery,
            ..Options::new("appd", "app", "APP", "1.2.3", dir.path(), &data_dir)
        };
        WARNED.take();
        let plan = Plan::of(&options, off);
        let sends = plan.sends();
        assert_eq!(spool.pending().unwrap().len(), 1, "touched too early");
        let sending = plan.carry_out();
        assert_eq!(sending.is_some(), sends);
        // Only a run that sends makes an install ID.
        assert_eq!(data_dir.join("install-id").exists(), sends);
        let left = spool.pending().unwrap().len();
        assert_eq!(data_dir.join("spool/rejected").exists(), left == 1);
        let did = match (sends, left) {
            (true, 1) => Did::Send,
            (false, 1) => Did::Leave,
            (false, 0) => Did::Delete,
            other => panic!("{other:?}"),
        };
        (did, WARNED.take())
    }

    /// The table in the README, and a run that sends.
    #[test]
    fn a_run_sends_leaves_or_deletes_the_spool() {
        let quiet = |did| (did, Vec::new());
        for off in [false, true] {
            // Opted out for good.
            assert_eq!(run(off, None), quiet(Did::Delete), "off: {off}");
            for endpoint in ["http://collector.example", "https:/x", ""] {
                let unsent = |keep| run(off, delivery(endpoint, "token", keep));
                assert_eq!(unsent(false), quiet(Did::Delete), "{endpoint}, off: {off}");
                assert_eq!(unsent(true), quiet(Did::Leave), "{endpoint}, off: {off}");
            }
        }
        for keep_unsent in [false, true] {
            let to_server = |off| run(off, delivery(HTTPS, "token", keep_unsent));
            assert_eq!(to_server(false), quiet(Did::Send));
            let unsent = if keep_unsent { Did::Leave } else { Did::Delete };
            assert_eq!(to_server(true), quiet(unsent));
        }
    }

    /// Every request would fail before it's sent, which looks like "no network": the spool would only
    /// grow. Another build may have the right ones, so what waits stays, whatever `keep_unsent` says.
    #[test]
    fn an_endpoint_or_token_that_no_request_can_use_is_warned_about() {
        let unusable = [
            ("https://", "secret"),
            ("https:///secret", "token"),
            ("https://:443", "secret"),
            ("https://secret host", "token"),
            ("https://secret\nhost", "token"),
            (HTTPS, "sec\nsecret"),
            (HTTPS, "secr\u{e9}t secret"),
        ];
        for (endpoint, token) in unusable {
            for keep_unsent in [false, true] {
                let (did, warned) = run(false, delivery(endpoint, token, keep_unsent));
                assert_eq!(did, Did::Leave, "{endpoint:?}, {token:?}");
                assert_eq!(warned.len(), 1, "{endpoint:?}, {token:?}: {warned:?}");
                assert!(!warned[0].contains("secret"), "{warned:?}");
            }
            // Turned off, the run wouldn't have sent.
            let off = run(true, delivery(endpoint, token, false));
            assert_eq!(off, (Did::Delete, Vec::new()));
        }
    }

    #[test]
    fn white_space_around_the_endpoint_and_the_token_does_no_harm() {
        let (did, warned) = run(
            false,
            delivery(&format!(" {HTTPS}/\r\n"), "\ttoken\n", false),
        );
        assert_eq!((did, warned.len()), (Did::Send, 0));
    }

    #[test]
    fn without_a_data_folder_nothing_is_touched() {
        // This test's own process, under nextest.
        let dir = tempfile::tempdir().unwrap();
        std::env::set_current_dir(dir.path()).unwrap();
        let waiting = Path::new("spool/0000000000001-1-000001.logs.json");
        std::fs::create_dir("spool").unwrap();
        std::fs::write(waiting, "x").unwrap();
        for off in [false, true] {
            for delivery in [
                None,
                delivery("", "", false),
                delivery(HTTPS, "token", false),
            ] {
                let wants = !off && delivery.as_ref().is_some_and(|d| d.endpoint == HTTPS);
                let options = Options {
                    delivery,
                    ..Options::new("appd", "app", "APP", "1.2.3", "logs", PathBuf::new())
                };
                let plan = Plan::of(&options, off);
                assert!(!plan.sends() && plan.carry_out().is_none());
                assert_eq!(WARNED.take().len(), usize::from(wants));
                assert!(waiting.exists());
                assert_eq!(std::fs::read_dir(".").unwrap().count(), 1);
            }
        }
    }
}
