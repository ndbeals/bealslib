//! Helpers for tests of servers and clients: a fresh endpoint, a server on it and a raw line
//! client.

use crate::rpc::{Hooks, NoHooks, serve};
use crate::{AsyncStream, Endpoint, bind_async, connect_async};
use jsonrpsee::RpcModule;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// A fresh endpoint. On Unix its socket lives in a temporary folder, removed on drop.
#[derive(Debug)]
pub struct TestEndpoint {
    /// The endpoint to bind and connect to.
    pub endpoint: Endpoint,
    _dir: Option<TempDir>,
}

/// An endpoint unique within this test run: `\\.\pipe\beals-ipc-test-<pid>-<counter>` on Windows,
/// `<tempdir>/ipc.sock` on Unix. Nothing is created in the real data folder.
///
/// # Panics
///
/// Panics when the endpoint cannot be made (a bad pipe name, or no temporary folder on Unix).
pub fn unique_endpoint() -> TestEndpoint {
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let address = format!(r"\\.\pipe\beals-ipc-test-{}-{n}", std::process::id());
        TestEndpoint {
            endpoint: Endpoint::raw(address).expect("test pipe name"),
            _dir: None,
        }
    }
    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().expect("temporary folder");
        TestEndpoint {
            endpoint: Endpoint::raw(dir.path().join("ipc.sock")).expect("test socket path"),
            _dir: Some(dir),
        }
    }
}

/// Binds a [`unique_endpoint`] and serves `module` on it in a background task, with
/// [`NoHooks`]. Must run inside a tokio runtime.
///
/// # Panics
///
/// Panics when the endpoint cannot be bound, or when called outside a tokio runtime.
#[must_use]
pub fn serve_for_test(module: RpcModule<()>) -> (TestEndpoint, CancellationToken) {
    let shutdown = CancellationToken::new();
    let (endpoint, _) = serve_with(module, shutdown.clone(), Arc::new(NoHooks));
    (endpoint, shutdown)
}

/// [`serve_for_test`] with hooks and a token of the caller's. The task ends when [`serve`] returns.
pub(crate) fn serve_with(
    module: RpcModule<()>,
    shutdown: CancellationToken,
    hooks: Arc<dyn Hooks>,
) -> (TestEndpoint, JoinHandle<()>) {
    let endpoint = unique_endpoint();
    let listener = bind_async(&endpoint.endpoint, None).expect("bind test endpoint");
    let server = tokio::spawn(serve(listener, module, shutdown, hooks));
    (endpoint, server)
}

/// How long a test client waits for a line or a connection before failing.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);

/// A raw line client for transport tests: writes and reads `\n`-terminated lines.
#[derive(Debug)]
pub struct LineClient {
    reader: BufReader<ReadHalf<AsyncStream>>,
    writer: WriteHalf<AsyncStream>,
}

impl LineClient {
    /// Connects to `endpoint`.
    ///
    /// # Panics
    ///
    /// Panics when the connection fails or takes longer than the client timeout.
    pub async fn connect(endpoint: &Endpoint) -> LineClient {
        let stream = tokio::time::timeout(CLIENT_TIMEOUT, connect_async(endpoint, CLIENT_TIMEOUT))
            .await
            .expect("connect timed out")
            .expect("connect");
        let (recv, send) = tokio::io::split(stream);
        LineClient {
            reader: BufReader::new(recv),
            writer: send,
        }
    }

    /// Writes `line` plus `\n`.
    pub async fn send(&mut self, line: &str) {
        self.send_partial(&format!("{line}\n")).await;
    }

    /// Writes `text` as is (no `\n` added).
    ///
    /// # Panics
    ///
    /// Panics when the write fails.
    pub async fn send_partial(&mut self, text: &str) {
        self.writer.write_all(text.as_bytes()).await.expect("write");
    }

    /// Writes `text` as is, ignoring write errors (the server may close mid-write).
    pub async fn try_send_partial(&mut self, text: &str) {
        let _ = self.writer.write_all(text.as_bytes()).await;
    }

    /// The next line (without `\n`); `None` at end of stream.
    ///
    /// # Panics
    ///
    /// Panics when no line arrives within the client timeout, or when the read fails.
    pub async fn recv_line(&mut self) -> Option<String> {
        let mut line = String::new();
        let n = tokio::time::timeout(CLIENT_TIMEOUT, self.reader.read_line(&mut line))
            .await
            .expect("no line within the timeout")
            .expect("read");
        (n > 0).then(|| line.trim_end_matches('\n').to_owned())
    }

    /// The next line, parsed as JSON.
    ///
    /// # Panics
    ///
    /// Panics when the stream ends, no line arrives in time, or the line is not JSON.
    pub async fn recv_json(&mut self) -> serde_json::Value {
        let line = self.recv_line().await.expect("unexpected end of stream");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad JSON {line:?}: {e}"))
    }

    /// Sends `line` and returns the next line as is.
    ///
    /// # Panics
    ///
    /// Panics when the write fails, or when no line arrives in time or the stream ends.
    pub async fn request_raw(&mut self, line: &str) -> String {
        self.send(line).await;
        self.recv_line().await.expect("unexpected end of stream")
    }

    /// Sends `line` and returns the next line parsed as JSON.
    ///
    /// # Panics
    ///
    /// Panics as [`send`](Self::send) and [`recv_json`](Self::recv_json) do.
    pub async fn request(&mut self, line: &str) -> serde_json::Value {
        self.send(line).await;
        self.recv_json().await
    }

    /// Whether the server closes the stream (EOF or a read error) within the timeout without
    /// sending anything first.
    pub async fn recv_eof(&mut self) -> bool {
        let mut line = String::new();
        match tokio::time::timeout(CLIENT_TIMEOUT, self.reader.read_line(&mut line)).await {
            Ok(Ok(0) | Err(_)) => true,
            Ok(Ok(_)) | Err(_) => false,
        }
    }
}
