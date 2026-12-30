//! The local HTTP server that the web app talks to. See `docs/SERVER.md`.
//!
//! This crate does no file I/O. Like [`mcbuilder_engine::load`], it asks its
//! caller for each file of the project by its path.

mod access;
mod api;
mod app;
mod jobs;
mod project;
#[cfg(test)]
mod types;

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::num::NonZeroUsize;
use std::sync::Arc;

use mcbuilder_engine::Registry;

use crate::jobs::Jobs;

/// The stack size of the threads that load projects. It is as large as the usual stack of a main
/// thread, so that a project that loads on the command line also loads here.
const STACK: usize = 8 << 20;

/// Returns the text of a project file, or why it cannot.
type Read = Box<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// What every request works with.
struct App {
    registry: Registry,
    read: Read,
    /// The threads of each job.
    threads: NonZeroUsize,
    /// The port listened on.
    port: u16,
    jobs: Jobs,
    /// Held while a node of a tree is opened, so that only one is at a time.
    opening: Arc<tokio::sync::Mutex<()>>,
}

/// Serves one project on 127.0.0.1 until the process ends.
///
/// `registry` and `read` are as in [`mcbuilder_engine::load`]. The server reads the files again for
/// every request that needs them. With port 0, it uses any free port. It tells `listening` the
/// address when it can take requests.
pub fn serve(
    registry: Registry,
    read: impl Fn(&str) -> Result<String, String> + Send + Sync + 'static,
    port: u16,
    threads: NonZeroUsize,
    listening: impl FnOnce(SocketAddr),
) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let app = Arc::new(App {
        registry,
        read: Box::new(read),
        threads,
        port: address.port(),
        jobs: Jobs::default(),
        opening: Arc::default(),
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .thread_stack_size(STACK)
        .build()?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::from_std(listener)?;
        listening(address);
        axum::serve(listener, api::router(app)).await
    })
}
