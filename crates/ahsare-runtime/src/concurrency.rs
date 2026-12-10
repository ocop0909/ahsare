//! Lightweight typed concurrency, task spawning, and location-transparent routing.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, RecvError, SendError, Sender, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};

/// Typed MPSC channel sender handle for Ahsare tasks.
pub struct AhsareSender<T> {
    inner: Sender<T>,
}

impl<T> Clone for AhsareSender<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T> std::fmt::Debug for AhsareSender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AhsareSender").finish_non_exhaustive()
    }
}

impl<T> AhsareSender<T> {
    /// Sends a value along the channel, returning an error if all receivers have dropped.
    pub fn send(&self, val: T) -> Result<(), SendError<T>> {
        self.inner.send(val)
    }
}

/// Typed MPSC channel receiver handle for Ahsare tasks.
pub struct AhsareReceiver<T> {
    inner: Receiver<T>,
}

impl<T> std::fmt::Debug for AhsareReceiver<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AhsareReceiver").finish_non_exhaustive()
    }
}

impl<T> AhsareReceiver<T> {
    /// Blocks until a value is received or all senders are dropped.
    pub fn recv(&self) -> Result<T, RecvError> {
        self.inner.recv()
    }

    /// Attempts to receive a pending value without blocking.
    pub fn try_recv(&self) -> Result<T, TryRecvError> {
        self.inner.try_recv()
    }
}

/// Creates a new unbounded typed MPSC channel pair `(`[`AhsareSender`]`, `[`AhsareReceiver`]`)`.
pub fn channel<T>() -> (AhsareSender<T>, AhsareReceiver<T>) {
    let (tx, rx) = mpsc::channel();
    (AhsareSender { inner: tx }, AhsareReceiver { inner: rx })
}

/// Spawns an isolated OS-backed task running `f` and returns its [`JoinHandle`].
pub fn spawn_task<F, R>(f: F) -> JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    thread::spawn(f)
}

/// Target endpoint for location-transparent message routing.
#[derive(Clone, Debug)]
pub enum Endpoint {
    /// In-process typed channel endpoint.
    Local(AhsareSender<i64>),
    /// Remote TCP socket endpoint.
    Remote(SocketAddr),
}

/// Routes `i64` payloads transparently across in-process channels and remote TCP sockets.
#[derive(Copy, Clone, Debug, Default)]
pub struct LocationTransparentRouter;

impl LocationTransparentRouter {
    /// Sends `value` to `endpoint` via an in-process channel (`Local`) or little-endian
    /// TCP frame (`Remote`).
    pub fn send_i64(endpoint: &Endpoint, value: i64) -> Result<(), String> {
        match endpoint {
            Endpoint::Local(sender) => sender
                .send(value)
                .map_err(|err| format!("local channel send failed: {err}")),
            Endpoint::Remote(addr) => {
                let mut stream = TcpStream::connect(addr)
                    .map_err(|err| format!("remote tcp connect to {addr} failed: {err}"))?;
                stream
                    .write_all(&value.to_le_bytes())
                    .map_err(|err| format!("remote tcp write to {addr} failed: {err}"))?;
                stream
                    .flush()
                    .map_err(|err| format!("remote tcp flush to {addr} failed: {err}"))?;
                Ok(())
            }
        }
    }

    /// Accepts a single TCP connection on `listener` and reads one little-endian `i64`.
    pub fn listen_remote_one(listener: &TcpListener) -> Result<i64, String> {
        let (mut stream, peer) = listener
            .accept()
            .map_err(|err| format!("tcp accept failed: {err}"))?;
        let mut buf = [0u8; 8];
        stream
            .read_exact(&mut buf)
            .map_err(|err| format!("tcp read from {peer} failed: {err}"))?;
        Ok(i64::from_le_bytes(buf))
    }
}
