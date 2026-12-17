//! [`RpcDaemon`]: beals-daemon's [Daemon] over this crate's client.

use super::{Client, LineError, MembersFn, connect};
use crate::{CONNECT_TIMEOUT, ConnectError, Endpoint};
use beals_daemon::{Connect, Daemon};
use beals_instance::{Home, Instance};
use jsonrpsee::core::ClientError;
use jsonrpsee::core::client::ClientT;
use jsonrpsee::core::rpc_params;
use serde::Deserialize;
use std::fmt;
use std::time::Duration;

/// The method a daemon answers with its info; only `protocol_version` is read.
pub const INFO_METHOD: &str = "daemon.info";
/// The method that asks a daemon to shut down.
pub const SHUTDOWN_METHOD: &str = "daemon.shutdown";

/// The [Daemon] of an app whose daemon serves [`INFO_METHOD`] and [`SHUTDOWN_METHOD`] on the
/// instance's endpoint.
#[derive(Clone)]
pub struct RpcDaemon<'a> {
    pub home: &'a Home,
    /// The connect timeout.
    pub timeout: Duration,
    /// Added to each request, as in [connect].
    pub members: Option<MembersFn>,
    /// How a protocol mismatch names the daemon (see [`Daemon::name`]).
    pub name: String,
    /// The instruction that ends that message (see [`Daemon::restart_hint`]).
    pub restart_hint: Option<String>,
    /// Set by tests: connect here instead of at the instance's endpoint.
    fixed: Option<Endpoint>,
}

impl<'a> RpcDaemon<'a> {
    /// A daemon at `home`'s instance endpoints, with [`CONNECT_TIMEOUT`] and no members.
    #[must_use]
    pub fn new(home: &'a Home) -> Self {
        RpcDaemon {
            home,
            timeout: CONNECT_TIMEOUT,
            members: None,
            name: "the daemon".to_owned(),
            restart_hint: None,
            fixed: None,
        }
    }

    /// Like [`RpcDaemon::new`], but every instance connects to `endpoint`.
    #[cfg(test)]
    fn at(home: &'a Home, endpoint: Endpoint) -> Self {
        RpcDaemon {
            fixed: Some(endpoint),
            ..Self::new(home)
        }
    }

    /// The one path both [`RpcDaemon::new`] and [`RpcDaemon::at`] connect through.
    async fn open(&self, instance: &Instance) -> Result<Client, ConnectError> {
        let endpoint = match &self.fixed {
            Some(endpoint) => endpoint.clone(),
            None => Endpoint::for_instance(self.home, instance, None).map_err(ConnectError::Io)?,
        };
        connect(&endpoint, self.timeout, self.members.clone()).await
    }
}

/// Whether `error` is the server ending the connection (end of stream), not a failed write or read.
fn closed_by_server(error: &ClientError) -> bool {
    matches!(error, ClientError::Transport(e) if matches!(e.downcast_ref(), Some(LineError::Closed)))
}

/// What [`RpcDaemon`] reads of the [`INFO_METHOD`] reply.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DaemonInfo {
    pub protocol_version: String,
}

/// Why a [`RpcDaemon`] call failed.
#[derive(Debug)]
pub enum RpcDaemonError {
    Connect(ConnectError),
    /// The call failed, or the daemon's answer was not what was expected (such as an info result
    /// without `protocol_version`).
    Call(ClientError),
}

impl fmt::Display for RpcDaemonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RpcDaemonError::Connect(e) => e.fmt(f),
            RpcDaemonError::Call(e) => write!(f, "the daemon call failed: {e}"),
        }
    }
}

impl std::error::Error for RpcDaemonError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RpcDaemonError::Connect(e) => Some(e),
            RpcDaemonError::Call(e) => Some(e),
        }
    }
}

impl Daemon for RpcDaemon<'_> {
    type Client = Client;
    type Error = RpcDaemonError;
    type Info = DaemonInfo;

    async fn connect(&self, instance: &Instance) -> Result<Client, Connect<RpcDaemonError>> {
        self.open(instance).await.map_err(|e| match e {
            ConnectError::NotRunning => Connect::NotRunning,
            e => Connect::Failed(RpcDaemonError::Connect(e)),
        })
    }

    async fn info(&self, client: &Client) -> Result<DaemonInfo, RpcDaemonError> {
        client
            .request(INFO_METHOD, rpc_params![])
            .await
            .map_err(RpcDaemonError::Call)
    }

    fn protocol_of(info: &DaemonInfo) -> &str {
        &info.protocol_version
    }

    /// A daemon that closes the connection before it answers is going down as asked, so that is
    /// success; `stop_daemon` waits for its lock either way. A refusal or any other error is not.
    async fn shutdown(&self, client: &Client) -> Result<(), RpcDaemonError> {
        match client
            .request::<serde_json::Value, _>(SHUTDOWN_METHOD, rpc_params![])
            .await
        {
            Ok(_) => Ok(()),
            // The client reports a closed connection as RestartNeeded around the transport error.
            Err(ClientError::RestartNeeded(error)) if closed_by_server(&error) => Ok(()),
            Err(error) => Err(RpcDaemonError::Call(error)),
        }
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn restart_hint(&self) -> Option<String> {
        self.restart_hint.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{serve_for_test, unique_endpoint};
    use crate::{
        bind_async,
        rpc::{NoHooks, serve},
    };
    use beals_daemon::{
        ExeSpec, StartOptions, Started, StopOptions, StopOutcome, connect_or_start,
        ensure_compatible, stop_daemon,
    };
    use beals_instance::{App, LockState, acquire, probe};
    use jsonrpsee::RpcModule;
    use serde_json::json;
    use std::cell::Cell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio_util::sync::CancellationToken;

    /// Tests that use `RpcDaemon::at` make nothing there; the others use their own folder.
    fn home() -> Home {
        let app = App::new("beals-ipc-test", "bealsipctest", "BEALSIPCTEST");
        Home::at(app, &std::env::temp_dir().join("beals-ipc-test")).unwrap()
    }

    fn info_module(info: serde_json::Value) -> RpcModule<()> {
        let mut module = RpcModule::new(());
        module
            .register_method(INFO_METHOD, move |_, (), _| info.clone())
            .unwrap();
        module
    }

    async fn protocol_of(info: serde_json::Value) -> Result<String, RpcDaemonError> {
        let (endpoint, _shutdown) = serve_for_test(info_module(info));
        let home = home();
        let daemon = RpcDaemon::at(&home, endpoint.endpoint.clone());
        let client = daemon
            .connect(&Instance::default_instance())
            .await
            .unwrap_or_else(|_| panic!("connect"));
        daemon.info(&client).await.map(|info| info.protocol_version)
    }

    #[tokio::test]
    async fn protocol_reads_only_protocol_version() {
        let info = json!({"version":"1","protocol_version":"0.10.0","pid":1,"uptime_secs":2,"elevated":false});
        assert_eq!(protocol_of(info).await.unwrap(), "0.10.0");
    }

    #[tokio::test]
    async fn the_mismatch_message_uses_the_name_and_hint() {
        let (endpoint, _shutdown) =
            serve_for_test(info_module(json!({"protocol_version":"9.0.0"})));
        let home = home();
        let mut daemon = RpcDaemon::at(&home, endpoint.endpoint.clone());
        let client = daemon
            .connect(&Instance::default_instance())
            .await
            .unwrap_or_else(|_| panic!("connect"));
        let err = ensure_compatible(&daemon, &client, "1.0.0")
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "the daemon speaks protocol 9.0.0, this client expects 1.0.0; restart the daemon"
        );
        daemon.name = "myappd".to_owned();
        daemon.restart_hint = Some("run `myapp daemon restart`".to_owned());
        let err = ensure_compatible(&daemon, &client, "1.0.0")
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "myappd speaks protocol 9.0.0, this client expects 1.0.0; run `myapp daemon restart`"
        );
    }

    #[tokio::test]
    async fn missing_protocol_version_is_an_error() {
        let result = protocol_of(json!({"version":"1"})).await;
        assert!(matches!(result, Err(RpcDaemonError::Call(_))), "{result:?}");
    }

    #[tokio::test]
    async fn shutdown_calls_the_method() {
        let called = Arc::new(AtomicBool::new(false));
        let mut module = RpcModule::new(());
        let seen = called.clone();
        module
            .register_method(SHUTDOWN_METHOD, move |_, (), _| {
                seen.store(true, Ordering::SeqCst);
                json!(null)
            })
            .unwrap();
        let (endpoint, _shutdown) = serve_for_test(module);
        let home = home();
        let daemon = RpcDaemon::at(&home, endpoint.endpoint.clone());
        let client = daemon
            .connect(&Instance::default_instance())
            .await
            .unwrap_or_else(|_| panic!("connect"));
        daemon.shutdown(&client).await.unwrap();
        assert!(called.load(Ordering::SeqCst));
    }

    /// A daemon that hangs up on the request (after reading it) has done what was asked; one that
    /// answers with an error has not.
    #[tokio::test]
    async fn shutdown_succeeds_when_the_daemon_hangs_up_but_not_when_it_refuses() {
        use tokio::io::AsyncBufReadExt;
        let endpoint = unique_endpoint();
        let listener = crate::bind_async(&endpoint.endpoint, None).unwrap();
        tokio::spawn(async move {
            let stream = listener.accept().await.unwrap();
            let mut line = String::new();
            tokio::io::BufReader::new(stream)
                .read_line(&mut line)
                .await
                .unwrap();
            // The stream drops here: the request is read, no answer is written.
        });
        let home = home();
        let daemon = RpcDaemon::at(&home, endpoint.endpoint.clone());
        let client = daemon
            .connect(&Instance::default_instance())
            .await
            .unwrap_or_else(|_| panic!("connect"));
        daemon.shutdown(&client).await.unwrap();

        let mut module = RpcModule::new(());
        module
            .register_method(SHUTDOWN_METHOD, |_, (), _| {
                Err::<(), _>(jsonrpsee::types::ErrorObjectOwned::owned(
                    -32000, "no", None::<()>,
                ))
            })
            .unwrap();
        let (endpoint, _shutdown) = serve_for_test(module);
        let daemon = RpcDaemon::at(&home, endpoint.endpoint.clone());
        let client = daemon
            .connect(&Instance::default_instance())
            .await
            .unwrap_or_else(|_| panic!("connect"));
        let err = daemon.shutdown(&client).await.unwrap_err();
        assert!(
            matches!(err, RpcDaemonError::Call(ClientError::Call(_))),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn no_daemon_is_not_running() {
        let endpoint = unique_endpoint();
        let home = home();
        let daemon = RpcDaemon::at(&home, endpoint.endpoint.clone());
        assert!(matches!(
            daemon.connect(&Instance::default_instance()).await,
            Err(Connect::NotRunning)
        ));
    }

    /// A daemon on the instance's own endpoint: holds the lock `d` until it was asked to shut down
    /// and has.
    fn serve_instance(home: &Home, instance: &Instance) {
        let lock = acquire(&home.paths(instance).unwrap(), "d").unwrap();
        let endpoint = Endpoint::for_instance(home, instance, None).unwrap();
        let listener = bind_async(&endpoint, Some(&lock)).unwrap();
        let stop = CancellationToken::new();
        let asked = stop.clone();
        let mut module = info_module(json!({"protocol_version": "0.1.0"}));
        module
            .register_method(SHUTDOWN_METHOD, move |_, (), _| {
                asked.cancel();
                json!(null)
            })
            .unwrap();
        tokio::spawn(async move {
            serve(listener, module, stop, Arc::new(NoHooks)).await;
            drop(lock);
        });
    }

    #[tokio::test]
    async fn the_whole_life_of_a_daemon_goes_through_the_instance_endpoint() {
        let tmp = tempfile::tempdir().unwrap();
        let app = App::new("beals-ipc-test", "bealsipctest", "BEALSIPCTEST");
        let home = Home::at(app, tmp.path()).unwrap();
        // The pid keeps runs apart on Windows, where the pipe name has no folder in it.
        let instance = Instance::new(&format!("t-{}", std::process::id())).unwrap();
        let paths = home.paths(&instance).unwrap();
        let daemon = RpcDaemon::new(&home);

        let starts = Cell::new(0);
        let hook = |_: std::process::Command| {
            starts.set(starts.get() + 1);
            serve_instance(&home, &instance);
            Ok(Started::Elsewhere)
        };
        let mut opts = StartOptions::new(ExeSpec {
            name: "d",
            env_var: "BEALSIPCTEST_DAEMON_PATH",
        });
        opts.explicit_exe = Some(std::env::current_exe().unwrap()); // never run: the hook starts it
        opts.hook = Some(&hook);

        let first = connect_or_start(&daemon, &home, &instance, &opts)
            .await
            .unwrap();
        let info = ensure_compatible(&daemon, &first, "0.1.0").await.unwrap();
        assert_eq!(info.protocol_version, "0.1.0");
        let second = connect_or_start(&daemon, &home, &instance, &opts)
            .await
            .unwrap();
        assert_eq!(starts.get(), 1);
        assert!(matches!(
            probe(&paths, "d").unwrap(),
            LockState::Held { .. }
        ));

        drop((first, second));
        let outcome = stop_daemon(&daemon, &home, &instance, &StopOptions::new("d")).await;
        assert!(matches!(outcome, Ok(StopOutcome::Stopped)), "{outcome:?}");
        assert_eq!(probe(&paths, "d").unwrap(), LockState::Free);
        let outcome = stop_daemon(&daemon, &home, &instance, &StopOptions::new("d")).await;
        assert!(
            matches!(outcome, Ok(StopOutcome::NotRunning)),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn stop_daemon_drives_it() {
        let endpoint = unique_endpoint();
        let home = home();
        let daemon = RpcDaemon::at(&home, endpoint.endpoint.clone());
        let outcome = stop_daemon(
            &daemon,
            &home,
            &Instance::default_instance(),
            &StopOptions::new("d"),
        )
        .await;
        assert!(
            matches!(outcome, Ok(StopOutcome::NotRunning)),
            "{outcome:?}"
        );
    }
}
