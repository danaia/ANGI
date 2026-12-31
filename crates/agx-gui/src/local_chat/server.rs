//! Own the llama.cpp server: one loopback process, for one model, for as long as the chat needs it.
use super::models::{self, Model};
use std::{
    fs::File,
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(super) const CONTEXT: u32 = 8192;
const LOAD_TIMEOUT: Duration = Duration::from_secs(180);

/// The server must never outlive the desktop and keep gigabytes of memory. The shell becomes the server
/// through exec; its background half waits on a pipe that only the desktop holds, so a crash, a refresh
/// (which execs the desktop in place) and a normal exit all end it.
const SUPERVISE: &str = r#"exec 3<&0
(read -r _ <&3; kill -9 $$) >/dev/null 2>&1 &
exec "$0" "$@" 3<&- </dev/null"#;

struct Running {
    child: Child,
    lifeline: Option<ChildStdin>,
    address: SocketAddr,
    model: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.lifeline.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub(super) struct Server(Option<Running>);

impl Server {
    pub fn stop(&mut self) {
        self.0 = None;
    }

    /// The address of a server that has `model` loaded, starting or replacing the process when needed.
    pub fn ensure(&mut self, program: &Path, model: &Model, cancel: &AtomicBool) -> Result<SocketAddr, String> {
        if let Some(running) = &mut self.0
            && running.model == model.path
            && matches!(running.child.try_wait(), Ok(None))
        {
            return Ok(running.address);
        }
        // Release the previous model before measuring what is free.
        self.stop();
        let (needed, free) = (model.memory_needed(), models::available_memory());
        if needed > free {
            return Err(format!(
                "{} needs about {} of free memory and {} is free. Choose a smaller model or close other apps.",
                model.name, models::gigabytes(needed), models::gigabytes(free)
            ));
        }
        let mut running = start(program, model).map_err(|error| format!("The model could not start: {error}"))?;
        let deadline = Instant::now() + LOAD_TIMEOUT;
        while !super::stream::healthy(running.address) {
            if cancel.load(Ordering::Relaxed) {
                return Err(String::new());
            }
            if !matches!(running.child.try_wait(), Ok(None)) {
                return Err(format!("{} stopped while loading. Details are in ~/.cache/agx/local-chat.log.", model.name));
            }
            if Instant::now() > deadline {
                return Err(format!("{} took too long to load.", model.name));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        let address = running.address;
        self.0 = Some(running);
        Ok(address)
    }
}

fn log_file() -> Option<File> {
    let folder = PathBuf::from(std::env::var_os("HOME")?).join(".cache/agx");
    std::fs::create_dir_all(&folder).ok()?;
    File::create(folder.join("local-chat.log")).ok()
}

fn start(program: &Path, model: &Model) -> std::io::Result<Running> {
    // Let the kernel choose a free loopback port, then hand it to the server.
    let address = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", SUPERVISE])
        .arg(program)
        .arg("-m")
        .arg(&model.path)
        .args(["--host", "127.0.0.1", "--port", &address.port().to_string()])
        .args(["-ngl", "99", "-c", &CONTEXT.to_string()])
        // One conversation: a single slot, no spare prompt cache in shared memory, a few checkpoints so
        // hybrid models such as Qwen3.5 can reuse the conversation so far.
        .args(["-np", "1", "--cache-ram", "0", "--ctx-checkpoints", "4", "--offline", "--no-ui"]);
    if model.mtp {
        command.args(["--spec-type", "draft-mtp"]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(log_file().map_or_else(Stdio::null, Stdio::from))
        .spawn()?;
    let lifeline = child.stdin.take();
    Ok(Running { child, lifeline, address, model: model.path.clone() })
}

pub(super) fn connect(address: SocketAddr) -> std::io::Result<TcpStream> {
    TcpStream::connect_timeout(&address, Duration::from_secs(2))
}
