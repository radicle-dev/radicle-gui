use axum::body::Body;
use futures_util::stream::{self, StreamExt};
use tokio::io::AsyncRead;
use tokio::process::{Child, Command};
use tokio_util::io::ReaderStream;

/// A `git` command in its own process group, out of reach of signals sent to
/// the daemon's group, e.g., Ctrl-C. The child is killed if it is dropped
/// before it is reaped.
pub fn git() -> Command {
    let mut command = Command::new("git");
    #[cfg(unix)]
    command.process_group(0);
    command.kill_on_drop(true);
    command
}

/// Stream `stdout` as a response body that owns `child`, so the child is
/// killed if the body is dropped before it ends, e.g., when the client
/// disconnects or the daemon exits.
pub fn body(mut child: Child, stdout: impl AsyncRead + Send + 'static) -> Body {
    let exit = stream::once(async move { child.wait().await })
        .filter_map(|_| async { None::<std::io::Result<_>> });
    Body::from_stream(ReaderStream::new(stdout).chain(exit))
}
