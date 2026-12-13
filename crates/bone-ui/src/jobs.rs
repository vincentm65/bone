use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::term::Term;

pub(crate) const KILL_GRACE: Duration = Duration::from_secs(2);
const BUFFER_MAX: usize = 4 << 20;
const FINISHED_KEPT: usize = 32;

#[derive(Debug, Clone)]
pub enum Command {
    Shell(String),
    Argv(Vec<String>),
}

impl Command {
    pub(crate) fn display(&self) -> String {
        match self {
            Command::Shell(s) => s.clone(),
            Command::Argv(v) => v.join(" "),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Stdin {
    Null,
    Text(String),
    Open,
}

#[derive(Debug, Clone)]
pub struct Spec {
    pub command: Command,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    pub stdin: Stdin,
    pub timeout: Option<Duration>,
    pub pty: Option<(u16, u16)>,
}

pub enum Event {
    Started(Option<u32>),
    Output(Stream, Vec<u8>),
    Exited(Exit),
}

pub type Sink = Arc<dyn Fn(u64, Event) + Send + Sync>;

pub(crate) enum Ctl {
    Write(Vec<u8>),
    CloseStdin,
    Cancel,
    Resize(u16, u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running,
    Exited,
    Cancelled,
    TimedOut,
    Failed,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Exited => "exited",
            State::Cancelled => "cancelled",
            State::TimedOut => "timed_out",
            State::Failed => "failed",
        }
    }
}

#[derive(Debug, Default)]
pub struct Exit {
    pub(crate) code: Option<i32>,
    pub(crate) signal: Option<i32>,
    pub(crate) cancelled: bool,
    pub(crate) timed_out: bool,
    pub(crate) error: Option<String>,
}

#[derive(Default)]
pub(crate) struct Output {
    pub(crate) tail: bone_lua::sys::Utf8Decoder,
    pub(crate) line: String,
    kept: String,
    truncated: bool,
    pub(crate) bytes: u64,
}

impl Output {
    pub(crate) fn decode(&mut self, chunk: &[u8]) -> String {
        self.bytes += chunk.len() as u64;
        self.tail.decode(chunk)
    }

    pub(crate) fn keep(&mut self, text: &str) {
        self.kept.push_str(text);
        if self.kept.len() > BUFFER_MAX {
            let mut cut = self.kept.len() - BUFFER_MAX;
            while !self.kept.is_char_boundary(cut) {
                cut += 1;
            }
            self.kept.drain(..cut);
            self.truncated = true;
        }
    }
}

pub struct Job {
    pub id: u64,
    pub name: Option<String>,
    pub(crate) command: String,
    pub(crate) pid: Option<u32>,
    pub(crate) state: State,
    started: Instant,
    pub(crate) finished: Option<Instant>,
    pub(crate) exit: Option<Exit>,
    pub(crate) ctl: mpsc::UnboundedSender<Ctl>,
    pub(crate) lines: bool,
    pub(crate) buffer: bool,
    pub(crate) out: Output,
    pub(crate) err: Output,
    pub(crate) on_stdout: Option<u64>,
    pub(crate) on_stderr: Option<u64>,
    pub(crate) on_exit: Option<u64>,
    pub term: Option<Term>,
}

impl Job {
    pub fn running(&self) -> bool {
        self.state == State::Running
    }

    pub(crate) fn callbacks(&self) -> impl Iterator<Item = u64> {
        [self.on_stdout, self.on_stderr, self.on_exit]
            .into_iter()
            .flatten()
    }

    pub fn status(&self) -> Json {
        let end = self.finished.unwrap_or_else(Instant::now);
        let mut v = json!({
            "id": self.id,
            "name": self.name,
            "cmd": self.command,
            "pid": self.pid,
            "state": self.state.name(),
            "running": self.running(),
            "elapsed_ms": end.duration_since(self.started).as_millis() as u64,
            "stdout_bytes": self.out.bytes,
            "stderr_bytes": self.err.bytes,
        });
        if let Some(e) = &self.exit {
            v["code"] = json!(e.code);
            v["signal"] = json!(e.signal);
            v["error"] = json!(e.error);
        }
        v
    }

    pub(crate) fn result(&self) -> Json {
        let mut v = self.status();
        let e = self.exit.as_ref();
        v["cancelled"] = json!(e.is_some_and(|e| e.cancelled));
        v["timed_out"] = json!(e.is_some_and(|e| e.timed_out));
        v["duration_ms"] = v["elapsed_ms"].clone();
        if self.buffer {
            v["stdout"] = json!(self.out.kept);
            v["stderr"] = json!(self.err.kept);
            v["truncated"] = json!(self.out.truncated || self.err.truncated);
        }
        v
    }
}

#[derive(Default)]
pub struct Jobs {
    pub list: Vec<Job>,
    finished: VecDeque<u64>,
}

impl Jobs {
    pub fn get(&self, id: u64) -> Option<&Job> {
        self.list.iter().find(|j| j.id == id)
    }

    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut Job> {
        self.list.iter_mut().find(|j| j.id == id)
    }

    pub fn forget_callbacks(&mut self, id: u64) -> Vec<u64> {
        let Some(j) = self.get_mut(id) else {
            return Vec::new();
        };
        let cbs = j.callbacks().collect();
        j.on_stdout = None;
        j.on_stderr = None;
        j.on_exit = None;
        cbs
    }

    pub fn running(&self) -> usize {
        self.list.iter().filter(|j| j.running()).count()
    }

    pub fn cancel_all(&mut self) {
        for j in &mut self.list {
            (j.on_stdout, j.on_stderr, j.on_exit) = (None, None, None);
            j.term = None;
            if j.running() {
                let _ = j.ctl.send(Ctl::Cancel);
            }
        }
    }

    pub(crate) fn retire(&mut self, id: u64) -> Vec<u64> {
        self.finished.push_back(id);
        let mut gone = Vec::new();
        while self.finished.len() > FINISHED_KEPT {
            if let Some(old) = self.finished.pop_front() {
                self.list.retain(|j| j.id != old);
                gone.push(old);
            }
        }
        gone
    }
}

pub struct Callbacks {
    pub name: Option<String>,
    pub lines: bool,
    pub buffer: bool,
    pub on_stdout: Option<u64>,
    pub on_stderr: Option<u64>,
    pub on_exit: Option<u64>,
}

impl Jobs {
    pub fn start(&mut self, id: u64, spec: Spec, cb: Callbacks, sink: Sink) {
        let (ctl, ctl_rx) = mpsc::unbounded_channel();
        let command = spec.command.display();
        let term = spec.pty.map(|(rows, cols)| Term::live(rows, cols));
        self.list.push(Job {
            id,
            name: cb.name,
            command,
            pid: None,
            state: State::Running,
            started: Instant::now(),
            finished: None,
            exit: None,
            ctl,
            lines: cb.lines,
            buffer: cb.buffer,
            out: Output::default(),
            err: Output::default(),
            on_stdout: cb.on_stdout,
            on_stderr: cb.on_stderr,
            on_exit: cb.on_exit,
            term,
        });
        tokio::spawn(run(id, spec, ctl_rx, sink));
    }
}

pub(crate) fn split_lines(buf: &mut String) -> Vec<String> {
    let Some(end) = buf.rfind('\n') else {
        return Vec::new();
    };
    let rest = buf.split_off(end + 1);
    let lines = buf
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
        .collect();
    *buf = rest;
    lines
}

struct Group(Option<u32>, bool);

impl Group {
    fn terminate(&self) {
        if let Some(pid) = self.0 {
            bone_lua::sys::terminate_tree(pid, self.1);
        }
    }

    fn kill(&self) {
        if let Some(pid) = self.0 {
            bone_lua::sys::kill_tree(pid);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

async fn pump(mut r: impl AsyncRead + Unpin, id: u64, stream: Stream, sink: Sink) {
    let mut buf = vec![0u8; 8192];
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => sink(id, Event::Output(stream, buf[..n].to_vec())),
        }
    }
}

type Pty = (
    Box<dyn AsyncRead + Unpin + Send>,
    Box<dyn AsyncWrite + Unpin + Send>,
    Box<dyn Fn(u16, u16) + Send>,
);

#[cfg(unix)]
fn attach_pty(cmd: &mut tokio::process::Command, rows: u16, cols: u16) -> std::io::Result<Pty> {
    use std::os::fd::AsRawFd;
    use tokio::net::unix::pipe;
    let (master, slave) = bone_lua::sys::open_pty(rows, cols)?;
    cmd.stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave)
        .env("TERM", "xterm-256color");
    bone_lua::sys::controlling_tty(cmd.as_std_mut());
    let fd = master.as_raw_fd();
    // SAFETY: fd is master's descriptor, open while master lives.
    unsafe {
        libc::fcntl(
            fd,
            libc::F_SETFL,
            libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK,
        )
    };
    let out = pipe::Receiver::from_owned_fd_unchecked(master.try_clone()?)?;
    let input = pipe::Sender::from_owned_fd_unchecked(master.try_clone()?)?;
    let resize = move |rows, cols| drop(bone_lua::sys::set_winsize(&master, rows, cols));
    Ok((Box::new(out), Box::new(input), Box::new(resize)))
}

#[cfg(not(unix))]
fn attach_pty(_: &mut tokio::process::Command, _: u16, _: u16) -> std::io::Result<Pty> {
    Err(std::io::Error::other("no pseudo-terminals on this system"))
}

async fn run(id: u64, spec: Spec, mut ctl: mpsc::UnboundedReceiver<Ctl>, sink: Sink) {
    #[cfg(windows)]
    if spec.pty.is_some() {
        return crate::conpty::run(id, spec, ctl, sink).await;
    }
    let mut cmd = match &spec.command {
        Command::Shell(s) => tokio::process::Command::from(bone_lua::sys::shell(
            s,
            !matches!(spec.stdin, Stdin::Null),
        )),
        Command::Argv(argv) => {
            let mut c = tokio::process::Command::new(bone_lua::sys::program(&argv[0]));
            bone_lua::sys::hide_window(c.as_std_mut());
            c.args(&argv[1..]);
            c
        }
    };
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(match spec.stdin {
            Stdin::Null => std::process::Stdio::null(),
            _ => std::process::Stdio::piped(),
        })
        .envs(spec.env.iter().cloned())
        .kill_on_drop(true);
    if let Some(cwd) = &spec.cwd {
        cmd.current_dir(cwd);
    }
    let pty = (spec.pty)
        .map(|(rows, cols)| attach_pty(&mut cmd, rows, cols))
        .transpose();
    if spec.pty.is_none() {
        bone_lua::sys::new_group(cmd.as_std_mut());
    }
    let spawned = pty.and_then(|pty| Ok((cmd.spawn()?, pty)));
    drop(cmd);
    let (mut child, pty) = match spawned {
        Ok(c) => c,
        Err(e) => {
            let error = format!("cannot run {}: {e}", spec.command.display());
            let exit = Exit {
                error: Some(error),
                ..Default::default()
            };
            sink(id, Event::Exited(exit));
            return;
        }
    };
    let mut group = Group(child.id(), pty.is_some());
    let pid = child.id();
    sink(id, Event::Started(pid));
    let (pty_out, stdin, resize) = match pty {
        Some((out, input, resize)) => (Some(out), Some(input), Some(resize)),
        None => (
            None,
            (child.stdin.take()).map(|s| Box::new(s) as Box<dyn AsyncWrite + Unpin + Send>),
            None,
        ),
    };
    let (mut stdin, writer) = stdin
        .map(|mut pipe| {
            let (w, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
            let task = async move {
                while let Some(data) = rx.recv().await {
                    if pipe.write_all(&data).await.is_err() {
                        return;
                    }
                }
            };
            (w, tokio::spawn(task))
        })
        .unzip();
    let tasks = [
        child
            .stdout
            .take()
            .map(|r| tokio::spawn(pump(r, id, Stream::Stdout, sink.clone()))),
        child
            .stderr
            .take()
            .map(|r| tokio::spawn(pump(r, id, Stream::Stderr, sink.clone()))),
        pty_out.map(|r| tokio::spawn(pump(r, id, Stream::Stdout, sink.clone()))),
        writer,
    ];
    if let Stdin::Text(text) = spec.stdin
        && let Some(w) = &stdin
    {
        let _ = w.send(text.into_bytes());
        if resize.is_none() {
            stdin = None;
        }
    }

    let mut exit = Exit::default();
    let deadline = spec.timeout.map(|t| tokio::time::Instant::now() + t);
    let mut kill_at: Option<tokio::time::Instant> = None;
    let far = || tokio::time::Instant::now() + Duration::from_secs(86_400);
    let status = loop {
        tokio::select! {
            st = child.wait() => break st,
            Some(c) = ctl.recv() => match c {
                Ctl::Write(data) => {
                    if let Some(w) = &stdin {
                        let _ = w.send(data);
                    }
                }
                Ctl::Resize(rows, cols) => {
                    if let Some(resize) = &resize {
                        resize(rows, cols);
                    }
                }
                Ctl::CloseStdin if resize.is_some() => {
                    let _ = stdin.as_ref().map(|w| w.send(vec![4]));
                }
                Ctl::CloseStdin => stdin = None,
                Ctl::Cancel if kill_at.is_none() => {
                    exit.cancelled = true;
                    group.terminate();
                    kill_at = Some(tokio::time::Instant::now() + KILL_GRACE);
                }
                Ctl::Cancel => {}
            },
            _ = tokio::time::sleep_until(deadline.unwrap_or_else(far)), if deadline.is_some() && kill_at.is_none() => {
                exit.timed_out = true;
                group.terminate();
                kill_at = Some(tokio::time::Instant::now() + KILL_GRACE);
            }
            _ = tokio::time::sleep_until(kill_at.unwrap_or_else(far)), if kill_at.is_some() => {
                group.kill();
                kill_at = Some(far());
            }
        }
    };
    drop(stdin);
    match status {
        Ok(st) => {
            exit.code = st.code();
            exit.signal = bone_lua::sys::exit_signal(&st);
        }
        Err(e) => exit.error = Some(e.to_string()),
    }
    if exit.cancelled || exit.timed_out {
        group.kill();
    }
    for mut r in tasks.into_iter().flatten() {
        let _ = tokio::time::timeout(Duration::from_secs(1), &mut r).await;
        r.abort();
    }
    group.0 = None;
    sink(id, Event::Exited(exit));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding_holds_back_split_characters() {
        let mut o = Output::default();
        let bytes = "é!".as_bytes();
        assert_eq!(o.decode(&bytes[..1]), "");
        assert_eq!(o.decode(&bytes[1..]), "é!");
        assert_eq!(o.bytes, 3);
        assert_eq!(o.decode(b"\xff"), "\u{fffd}");
    }

    #[test]
    fn lines_split_off_complete_ones() {
        let mut buf = "a\r\nb\nc".to_owned();
        assert_eq!(split_lines(&mut buf), ["a", "b"]);
        assert_eq!(buf, "c");
        assert!(split_lines(&mut buf).is_empty());
    }

    #[test]
    fn kept_output_drops_the_start() {
        let mut o = Output::default();
        o.keep(&"x".repeat(BUFFER_MAX));
        o.keep("yz");
        assert_eq!(o.kept.len(), BUFFER_MAX);
        assert!(o.truncated && o.kept.ends_with("yz"));
    }
}
