use std::io;
use std::process::ExitStatus;

use axum::body::Body;
use futures_util::stream::{self, StreamExt};
use tokio::io::AsyncRead;
use tokio::process::{Child, Command};
use tokio_util::io::ReaderStream;

/// A `git` command in its own process group, out of reach of signals sent to
/// the daemon's group, e.g., Ctrl-C. The child is killed if it is dropped
/// before it is reaped.
pub fn git() -> Command {
    command("git")
}

fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(unix)]
    command.process_group(0);
    command.kill_on_drop(true);
    command
}

/// Which exit statuses mean that a process's output is incomplete.
#[derive(Clone, Copy)]
pub enum Truncated {
    /// Any unsuccessful exit, e.g., for `git archive`.
    OnFailure,
    /// Only termination by a signal, e.g., for `git http-backend`. It exits
    /// with 1 both after an in-band protocol error and when its `upload-pack`
    /// dies, so a status of 1 does not tell whether the output is complete.
    OnSignal,
}

/// Stream `stdout` as a response body that owns `child`, so the child is
/// killed if the body is dropped before it ends, e.g., when the client
/// disconnects or the daemon exits. The body ends with an error if the exit
/// status means the output is incomplete, so that hyper aborts the response
/// instead of completing it.
pub fn body(
    mut child: Child,
    stdout: impl AsyncRead + Send + 'static,
    truncated: Truncated,
) -> Body {
    let exit = stream::once(async move { child.wait().await })
        .filter_map(move |status| async move { exit_error(status, truncated).map(Err) });
    Body::from_stream(ReaderStream::new(stdout).chain(exit))
}

/// The error that ends a response body if the output is incomplete.
fn exit_error(status: io::Result<ExitStatus>, truncated: Truncated) -> Option<io::Error> {
    let complete = |status: ExitStatus| match truncated {
        Truncated::OnFailure => status.success(),
        Truncated::OnSignal => status.code().is_some(),
    };
    match status {
        Ok(status) if complete(status) => None,
        Ok(status) => Some(io::Error::other(format!("git exited with {status}"))),
        Err(e) => Some(e),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::Stdio;
    use std::time::Duration;

    use super::*;

    fn exited(code: i32) -> io::Result<ExitStatus> {
        Ok(ExitStatus::from_raw(code << 8))
    }

    fn killed(signal: i32) -> io::Result<ExitStatus> {
        Ok(ExitStatus::from_raw(signal))
    }

    #[test]
    fn test_exit_error_on_failure() {
        assert!(exit_error(exited(0), Truncated::OnFailure).is_none());
        assert!(exit_error(exited(1), Truncated::OnFailure).is_some());
        assert!(exit_error(killed(9), Truncated::OnFailure).is_some());
    }

    #[test]
    fn test_exit_error_on_signal() {
        assert!(exit_error(exited(0), Truncated::OnSignal).is_none());
        assert!(exit_error(exited(1), Truncated::OnSignal).is_none());
        assert!(exit_error(killed(9), Truncated::OnSignal).is_some());
    }

    #[test]
    fn test_exit_error_on_wait_error() {
        let status = Err(io::Error::other("wait failed"));
        assert!(exit_error(status, Truncated::OnSignal).is_some());
    }

    /// Run `script` through `sh` and collect its output as a response body.
    async fn collect(script: &str, truncated: Truncated) -> Result<Vec<u8>, axum::Error> {
        let mut child = command("sh")
            .args(["-c", script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        axum::body::to_bytes(body(child, stdout, truncated), usize::MAX)
            .await
            .map(|bytes| bytes.to_vec())
    }

    #[tokio::test]
    async fn test_body_complete() {
        let body = collect("printf abc", Truncated::OnFailure).await.unwrap();
        assert_eq!(body, b"abc");
    }

    #[tokio::test]
    async fn test_body_ends_with_error_when_killed() {
        let script = "printf abc; kill -9 $$";
        assert!(collect(script, Truncated::OnFailure).await.is_err());
        assert!(collect(script, Truncated::OnSignal).await.is_err());
    }

    #[tokio::test]
    async fn test_body_exit_code() {
        let script = "printf abc; exit 1";
        assert!(collect(script, Truncated::OnFailure).await.is_err());
        assert!(collect(script, Truncated::OnSignal).await.is_ok());
    }

    #[tokio::test]
    async fn test_child_in_own_process_group() {
        let body = collect("echo $$ $(ps -o pgid= -p $$)", Truncated::OnFailure)
            .await
            .unwrap();
        let output = String::from_utf8(body).unwrap();
        let ids: Vec<&str> = output.split_whitespace().collect();
        assert_eq!(ids.len(), 2, "{output}");
        assert_eq!(ids[0], ids[1], "the child leads its own process group");
    }

    #[tokio::test]
    async fn test_dropped_body_kills_child() {
        let tmp = tempfile::tempdir().unwrap();
        let marker = tmp.path().join("alive");
        let script = format!("sleep 0.5 && touch {}", marker.display());
        let mut child = command("sh")
            .args(["-c", &script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();

        drop(body(child, stdout, Truncated::OnFailure));
        tokio::time::sleep(Duration::from_secs(1)).await;

        assert!(!marker.exists(), "the child outlived its body");
    }
}
