use std::path::PathBuf;
use std::process::{Command, ExitStatus};

pub fn shell_name() -> &'static str {
    if cfg!(windows) { "PowerShell" } else { "bash" }
}

pub fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(cmd, CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

pub fn shell(script: &str, interactive: bool) -> Command {
    #[cfg(unix)]
    {
        let _ = interactive;
        let mut c = Command::new("bash");
        c.arg("-c").arg(script);
        c
    }
    #[cfg(windows)]
    {
        let mut c = Command::new(powershell());
        hide_window(&mut c);
        c.args(["-NoLogo", "-NoProfile"])
            .args((!interactive).then_some("-NonInteractive"))
            .args(["-Command", script]);
        c
    }
}

#[cfg(windows)]
fn powershell() -> &'static str {
    static FOUND: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    FOUND.get_or_init(|| {
        let mut probe = Command::new("pwsh");
        hide_window(&mut probe);
        let pwsh = probe
            .args(["-NoLogo", "-NoProfile", "-Command", "exit 0"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if pwsh.is_ok_and(|s| s.success()) {
            "pwsh"
        } else {
            "powershell"
        }
    })
}

pub fn program(program: &str) -> std::ffi::OsString {
    #[cfg(windows)]
    if std::path::Path::new(program).extension().is_none()
        && !program.contains(['/', '\\'])
        && let Some(path) = std::env::var_os("PATH")
    {
        for dir in std::env::split_paths(&path) {
            if dir.join(format!("{program}.exe")).is_file() {
                break;
            }
            for ext in ["cmd", "bat"] {
                let script = dir.join(format!("{program}.{ext}"));
                if script.is_file() {
                    return script.into_os_string();
                }
            }
        }
    }
    program.into()
}

pub fn new_group(cmd: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(cmd, 0);
    #[cfg(not(unix))]
    hide_window(cmd);
}

pub fn terminate_tree(pid: u32, hangup: bool) {
    #[cfg(unix)]
    // SAFETY: kill takes plain integers and touches none of our memory.
    unsafe {
        libc::kill(
            -(pid as i32),
            if hangup { libc::SIGHUP } else { libc::SIGTERM },
        );
    }
    #[cfg(windows)]
    let _ = hangup;
    #[cfg(windows)]
    kill_tree(pid);
}

pub fn kill_tree(pid: u32) {
    #[cfg(unix)]
    // SAFETY: kill takes plain integers and touches none of our memory.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        use std::process::Stdio;
        let mut taskkill = Command::new("taskkill");
        hide_window(&mut taskkill);
        let _ = taskkill
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub fn tree_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: kill takes plain integers; signal 0 only checks that the group exists.
        let result = unsafe { libc::kill(-(pid as i32), 0) };
        result == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

#[cfg(unix)]
pub fn open_pty(
    rows: u16,
    cols: u16,
) -> std::io::Result<(std::os::fd::OwnedFd, std::os::fd::OwnedFd)> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let (mut master, mut slave) = (-1, -1);
    let ws = winsize(rows, cols);
    // SAFETY: master and slave are live out locals, the name and termios pointers
    // may be null, and openpty only reads ws, which outlives the call.
    let r = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            (&raw const ws).cast_mut(),
        )
    };
    if r != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: openpty succeeded, so both are open descriptors that nothing else owns.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    for fd in [&master, &slave] {
        // SAFETY: fd is open for as long as it is borrowed here.
        unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    Ok((master, slave))
}

#[cfg(unix)]
pub fn set_winsize(
    master: &impl std::os::fd::AsRawFd,
    rows: u16,
    cols: u16,
) -> std::io::Result<()> {
    let ws = winsize(rows, cols);
    // SAFETY: the descriptor is open while master is borrowed, and ws outlives the call.
    if unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &ws) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn winsize(rows: u16, cols: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows.max(1),
        ws_col: cols.max(1),
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

#[cfg(unix)]
pub fn controlling_tty(cmd: &mut Command) {
    // SAFETY: the child runs only setsid and ioctl, async-signal-safe system calls,
    // between fork and exec.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(cmd, || {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

pub fn exit_signal(status: &ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        std::os::unix::process::ExitStatusExt::signal(status)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

#[cfg(unix)]
pub fn signal_ignored(signal: i32) -> bool {
    // SAFETY: all zeros is a valid libc::sigaction.
    let mut old: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: a null new action only reads the current one into old, a live local.
    unsafe {
        libc::sigaction(signal, std::ptr::null(), &mut old) == 0
            && old.sa_sigaction == libc::SIG_IGN
    }
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::home_dir().filter(|h| !h.as_os_str().is_empty())
}

pub fn current_exe() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if exe.exists() {
        return Ok(exe);
    }
    let replaced = (exe.to_str())
        .and_then(|p| p.strip_suffix(" (deleted)"))
        .map(PathBuf::from);
    Ok(replaced.filter(|p| p.exists()).unwrap_or(exe))
}

pub struct Restart {
    program: PathBuf,
    args: Vec<std::ffi::OsString>,
}

static RESTART: std::sync::Mutex<Option<Restart>> = std::sync::Mutex::new(None);

pub fn request_restart(program: Option<PathBuf>, args: Option<Vec<String>>) -> std::io::Result<()> {
    let program = match program {
        Some(program) => program,
        None => current_exe()?,
    };
    let args = match args {
        Some(args) => args.into_iter().map(Into::into).collect(),
        None => std::env::args_os().skip(1).collect(),
    };
    *RESTART.lock().unwrap_or_else(|e| e.into_inner()) = Some(Restart { program, args });
    Ok(())
}

pub fn take_restart() -> Option<Restart> {
    RESTART.lock().unwrap_or_else(|e| e.into_inner()).take()
}

impl Restart {
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        cmd
    }

    #[cfg(unix)]
    pub fn replace(self) -> std::io::Error {
        std::os::unix::process::CommandExt::exec(&mut self.command())
    }

    #[cfg(not(unix))]
    pub fn replace(self) -> std::io::Error {
        match self.command().status() {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(e) => e,
        }
    }

    pub fn spawn(self) -> std::io::Result<()> {
        let mut cmd = self.command();
        cmd.stdin(std::process::Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0000_0208);
        cmd.spawn().map(drop)
    }
}

#[derive(Default)]
pub struct Utf8Decoder {
    tail: Vec<u8>,
}

impl Utf8Decoder {
    pub fn decode(&mut self, bytes: &[u8]) -> String {
        self.tail.extend_from_slice(bytes);
        let valid = match std::str::from_utf8(&self.tail) {
            Ok(_) => self.tail.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => self.tail.len(),
        };
        let rest = self.tail.split_off(valid);
        let text = String::from_utf8_lossy(&self.tail).into_owned();
        self.tail = rest;
        text
    }

    pub fn finish(&mut self) -> String {
        String::from_utf8_lossy(&std::mem::take(&mut self.tail)).into_owned()
    }
}
