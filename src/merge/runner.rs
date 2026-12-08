use std::{ffi::OsString, pin::Pin, process::Stdio};

use futures_util::{Stream, stream::unfold};
use tokio::{io::{AsyncBufReadExt, BufReader}, process::Command};

use crate::merge::errors::MergeError;

#[derive(Debug)]
pub struct ProcessOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug)]
pub struct ProcessExit {
    pub code: i32,
    pub stderr: String,
}

pub struct StreamedProcess<'a> {
    pub stdout: Pin<Box<dyn Stream<Item = Result<String, MergeError>> + Send + 'a>>,
    pub wait: Pin<Box<dyn Future<Output = Result<ProcessExit, MergeError>> + Send + 'a>>,
}


pub trait ProcessRunner: Sync {
    fn run<'a>(
        &'a self,
        binary: &'static str,
        args: &'a [OsString],
    ) -> impl Future<Output = Result<ProcessOutput, MergeError>> + Send + 'a;

    fn run_streaming<'a>(
        &'a self,
        binary: &'static str,
        args: &'a [OsString],
    ) -> impl Future<Output = Result<StreamedProcess<'a>, MergeError>> + Send + 'a;
}

pub struct TokioRunner;

impl ProcessRunner for TokioRunner {
    fn run<'a>(
        &'a self,
        binary: &'static str,
        args: &'a [OsString],
    ) -> impl Future<Output = Result<ProcessOutput, MergeError>> + Send + 'a {
        async move {
            let output = Command::new(binary)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .output()
                .await
                .map_err(|source| MergeError::Spawn { binary, source })?;

            Ok(ProcessOutput {
                code: output.status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            })
        }
    }

    fn run_streaming<'a>(
        &'a self,
        binary: &'static str,
        args: &'a [OsString],
    ) -> impl Future<Output = Result<StreamedProcess<'a>, MergeError>> + Send + 'a {
        async move {
            let mut child = Command::new(binary)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .map_err(|source| MergeError::Spawn { binary, source })?;

            let stdout = child.stdout.take().expect("stdout was piped");
            let stderr = child.stderr.take().expect("stderr was piped");

            // Drain stderr on a separate task so the child never blocks on a
            // full stderr pipe while we are still reading stdout.
            let stderr_task = tokio::spawn(async move {
                let mut collected = String::new();
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    collected.push_str(&line);
                    collected.push('\n');
                }
                collected
            });

            // Yield stdout line-by-line as it is produced. After an I/O error
            // the stream emits the error; the caller's `?` ends consumption
            // (a further poll would simply error again).
            let stdout_lines = BufReader::new(stdout).lines();
            let stdout_stream =
                Box::pin(unfold(stdout_lines, |mut lines| async move {
                    match lines.next_line().await {
                        Ok(Some(line)) => Some((Ok(line), lines)),
                        Ok(None) => None,
                        Err(source) => Some((Err(MergeError::Io { source }), lines)),
                    }
                }));

            let wait = Box::pin(async move {
                // The child is only moved here; both pipes were already taken
                // above and are being drained, so `wait` cannot deadlock.
                let status = child
                    .wait()
                    .await
                    .map_err(|source| MergeError::Io { source })?;

                // Stderr EOF happens when the child exits and the pipe closes,
                // so by the time `wait` resolves the drain task has everything.
                let stderr = stderr_task.await.unwrap_or_default();

                Ok(ProcessExit {
                    code: status.code().unwrap_or(-1),
                    stderr: stderr.trim().to_string(),
                })
            });

            Ok(StreamedProcess {
                stdout: stdout_stream,
                wait,
            })
        }
    }
}
