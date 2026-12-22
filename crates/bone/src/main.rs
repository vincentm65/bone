#![cfg_attr(all(windows, feature = "windowed"), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use bone_core::Core;
use bone_core::scripting;
use bone_proto::{Connection, transport::default_socket_path};
use bone_server::{Listener, Server};
use bone_tui::RunOptions;

const USAGE: &str = "\
usage: bone [-r [ID]] [--connect [PATH]]
       bone --gui [--connect [PATH]]
       bone --headless [--listen [PATH]]

  (no options)      open the TUI on the server at the default PATH if one
                    is running; otherwise start the core as a process of
                    its own, which exits with its last client
  -r, --resume [ID] reopen session ID, or the newest session
  --connect [PATH]  open the TUI on a server started with --listen
  --gui             open the desktop GUI instead of the TUI, on the same
                    core (not in a --no-default-features build). A GUI
                    already running opens the window there, without
                    starting over
  --headless        run the core without a UI and serve the bone API
                    (JSON-RPC 2.0, one JSON message per line) on stdin/stdout
  --exit-idle       with --listen: exit when the last client disconnects
                    (how the TUI and the GUI start their shared core)
  --listen [PATH]   with --headless: serve on a Unix socket (a named pipe on
                    Windows) instead of stdio
  desktop           npm installs only: add the desktop app to your app
                    menu, Applications or Start menu; --remove takes it away
  -h, --help        show this help
  -V, --version     show the version

PATH defaults to $XDG_RUNTIME_DIR/bone3/bone.sock (\\\\.\\pipe\\bone3-USERNAME
on Windows).

Configuration lives in ~/.bone (or $BONE_CONFIG_DIR):
  core.lua    providers, system prompt, Lua tools and hooks
  tui.lua     keymaps, options, commands and events for the TUI
  lua/        modules for require()
  sessions/   saved sessions

Environment variables override core.lua for one run:
  BONE_BASE_URL, BONE_MODEL       use this OpenAI-compatible endpoint and model
  BONE_API_KEY, BONE_REASONING_EFFORT, BONE_SYSTEM_PROMPT
  BONE_APPROVAL=auto              the approve plugin (if installed) never asks
  BONE_DATA_DIR                   where sessions are stored
  BONE_DEBUG_HTTP=DIR             save each model request and raw response in DIR";

#[derive(Debug, PartialEq)]
enum Mode {
    Stdio,
    Listen {
        path: PathBuf,
        exit_idle: bool,
    },
    Tui {
        connect: Option<PathBuf>,
        resume: Option<Option<String>>,
    },
    Gui {
        connect: Option<PathBuf>,
    },
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Mode>, String> {
    let mut args = args.into_iter().peekable();
    let mut headless = false;
    let mut listen = None;
    let mut connect = None;
    let mut resume = None;
    let mut gui = false;
    let mut exit_idle = false;
    while let Some(arg) = args.next() {
        let mut value = || args.next_if(|a| !a.starts_with('-'));
        match arg.as_str() {
            "--headless" => headless = true,
            "--gui" => gui = true,
            "--listen" => listen = Some(value().map_or_else(default_socket_path, PathBuf::from)),
            "--exit-idle" => exit_idle = true,
            "--connect" => connect = Some(value().map_or_else(default_socket_path, PathBuf::from)),
            "-r" | "--resume" => resume = Some(value()),
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("bone {}", version());
                return Ok(None);
            }
            "desktop" => {
                return Err("bone desktop is for the npm install (bone-agent); the install script adds the app menu entry itself, so run it again to put the entry back".into());
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    if headless {
        if gui {
            return Err("--gui and --headless are different ways to run bone".into());
        }
        if connect.is_some() || resume.is_some() {
            return Err("--connect and --resume are for the TUI, not --headless".into());
        }
        return Ok(Some(match listen {
            Some(path) => Mode::Listen { path, exit_idle },
            None if exit_idle => return Err("--exit-idle needs --listen".into()),
            None => Mode::Stdio,
        }));
    }
    if listen.is_some() || exit_idle {
        return Err("--listen needs --headless".into());
    }
    if gui {
        if resume.is_some() {
            return Err("--resume is for the TUI, not --gui".into());
        }
        return Ok(Some(Mode::Gui { connect }));
    }
    Ok(Some(Mode::Tui { connect, resume }))
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn tune_malloc() {
    for (var, param, value) in [
        ("MALLOC_ARENA_MAX", libc::M_ARENA_MAX, 2),
        ("MALLOC_MMAP_THRESHOLD_", libc::M_MMAP_THRESHOLD, 128 << 10),
        ("MALLOC_TRIM_THRESHOLD_", libc::M_TRIM_THRESHOLD, 128 << 10),
    ] {
        if std::env::var_os(var).is_none() {
            // SAFETY: mallopt takes integers, and main calls this before any thread starts.
            unsafe { libc::mallopt(param, value) };
        }
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn tune_malloc() {}

fn time_locale() {
    // SAFETY: setlocale changes process-wide state that other threads read, and main
    // calls this before any thread starts; the empty C string outlives the call.
    unsafe { libc::setlocale(libc::LC_TIME, c"".as_ptr()) };
}

fn default_home() {
    if cfg!(windows)
        && std::env::var_os("HOME").is_none_or(|h| h.is_empty())
        && let Some(profile) = std::env::var_os("USERPROFILE").filter(|p| !p.is_empty())
    {
        // SAFETY: main calls this first, before any thread exists to read the environment.
        unsafe { std::env::set_var("HOME", profile) };
    }
}

fn npm_install_kind() {
    if std::env::var_os("BONE_INSTALL_KIND").is_some() {
        return;
    }
    let in_npm = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.canonicalize().ok())
        .is_some_and(|exe| exe.components().any(|c| c.as_os_str() == "node_modules"));
    if in_npm {
        // SAFETY: main calls this before any thread exists to read the environment.
        unsafe { std::env::set_var("BONE_INSTALL_KIND", "npm") };
    }
}

fn main() -> ExitCode {
    default_home();
    npm_install_kind();
    tune_malloc();
    time_locale();
    if std::env::args_os().len() == 2
        && std::env::args_os()
            .nth(1)
            .is_some_and(|a| a == "--clipboard-read")
    {
        return bone_tui::run_clipboard_helper();
    }
    let mode = match parse_args(std::env::args().skip(1)) {
        Ok(Some(mode)) => mode,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bone: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    #[cfg(feature = "gui")]
    if let Mode::Gui { connect: None } = &mode
        && !private_core(|k| std::env::var_os(k))
        && bone_gui::request_window()
    {
        return ExitCode::SUCCESS;
    }
    #[cfg(not(feature = "gui"))]
    if let Mode::Gui { .. } = &mode
        && let Some(code) = gui_beside()
    {
        return code;
    }
    let config_dir = bone_lua::config_dir();
    if let Err(e) = bone_lua::write_docs(&config_dir) {
        eprintln!(
            "bone: cannot write {}: {e}",
            config_dir.join("docs").display()
        );
    }
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let stops = cfg!(unix) && matches!(mode, Mode::Stdio | Mode::Tui { .. });
    let code = match runtime.block_on(async {
        match if stops { stop_signal().ok() } else { None } {
            Some(stop) => tokio::select! { r = run(mode, config_dir) => r, _ = stop => Ok(()) },
            None => run(mode, config_dir).await,
        }
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, why)) => {
            eprintln!("bone: {why}");
            ExitCode::from(code)
        }
    };
    bone_core::tools::kill_all_jobs();
    runtime.shutdown_background();
    if let Some(restart) = bone_lua::sys::take_restart() {
        eprintln!("bone: cannot restart: {}", restart.replace());
        return ExitCode::FAILURE;
    }
    code
}

fn stop_signal() -> std::io::Result<impl Future<Output = ()>> {
    #[cfg(unix)]
    let (mut int, mut term, mut hup) = {
        use tokio::signal::unix::{SignalKind, signal};
        let watch = |kind: SignalKind| {
            (!bone_lua::sys::signal_ignored(kind.as_raw_value()))
                .then(|| signal(kind))
                .transpose()
        };
        (
            watch(SignalKind::interrupt())?,
            watch(SignalKind::terminate())?,
            watch(SignalKind::hangup())?,
        )
    };
    #[cfg(windows)]
    let (mut int, mut term) = {
        use tokio::signal::windows::{ctrl_c, ctrl_close};
        (ctrl_c()?, ctrl_close()?)
    };
    Ok(async move {
        #[cfg(unix)]
        let (int, term, hup) = (recv(&mut int), recv(&mut term), recv(&mut hup));
        #[cfg(windows)]
        let (int, term, hup) = (int.recv(), term.recv(), std::future::pending::<()>());
        tokio::select! {
            _ = int => {}
            _ = term => {}
            _ = hup => {}
        }
    })
}

#[cfg(unix)]
async fn recv(signal: &mut Option<tokio::signal::unix::Signal>) {
    match signal {
        Some(signal) => drop(signal.recv().await),
        None => std::future::pending().await,
    }
}

fn private_core(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    [
        "BONE_CONFIG_DIR",
        "BONE_DATA_DIR",
        "BONE_MODEL",
        "BONE_BASE_URL",
        "BONE_API_KEY",
        "BONE_REASONING_EFFORT",
        "BONE_SYSTEM_PROMPT",
        "BONE_APPROVAL",
        "BONE_DEBUG_HTTP",
    ]
    .iter()
    .any(|name| env(name).is_some_and(|value| !value.is_empty()))
}

fn version() -> String {
    match bone_lua::GIT_COMMIT {
        "" => env!("CARGO_PKG_VERSION").to_owned(),
        c => format!("{} ({c})", env!("CARGO_PKG_VERSION")),
    }
}

type StartupResult<T> = Result<T, (u8, String)>;

fn server(config_dir: &Path) -> StartupResult<Server> {
    scripting::load(config_dir)
        .map(|loaded| Server::new(Arc::new(Core::from_loaded(loaded))))
        .map_err(|why| (2, why))
}

async fn wait_idle(mut count: tokio::sync::watch::Receiver<usize>, listener: &Listener) {
    let grace = std::time::Duration::from_millis(300);
    if tokio::time::timeout(
        std::time::Duration::from_secs(10),
        count.wait_for(|n| *n > 0),
    )
    .await
    .is_err()
    {
        return;
    }
    loop {
        if count.wait_for(|n| *n == 0).await.is_err() {
            return;
        }
        tokio::time::sleep(grace).await;
        if *count.borrow_and_update() == 0 {
            listener.unlink();
            return;
        }
    }
}

async fn spawn_core(path: &Path) -> StartupResult<Connection> {
    let exe = bone_lua::sys::current_exe()
        .map_err(|e| (1, format!("cannot find this bone to start the core: {e}")))?;
    let log = if cfg!(windows) {
        std::env::temp_dir().join("bone3-core.log")
    } else {
        path.with_file_name("core.log")
    };
    let log_file = std::fs::File::create(&log)
        .map_err(|e| (1, format!("cannot write {}: {e}", log.display())))?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--headless")
        .arg("--listen")
        .arg(path)
        .arg("--exit-idle")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(log_file);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0000_0208);
    let mut child = cmd
        .spawn()
        .map_err(|e| (1, format!("cannot start the core: {e}")))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match bone_proto::client::connect(path).await {
            Ok(conn) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(conn);
            }
            Err(e) if matches!(child.try_wait(), Ok(Some(_))) => {
                if let Ok(conn) = bone_proto::client::connect(path).await {
                    return Ok(conn);
                }
                let mut why = std::fs::read_to_string(&log).unwrap_or_default();
                if why.trim().is_empty() {
                    why = format!("cannot connect: {e}");
                }
                return Err((1, format!("the core exited at startup: {}", why.trim())));
            }
            Err(e) if std::time::Instant::now() > deadline => {
                let _ = child.kill();
                return Err((
                    1,
                    format!("cannot connect to the core at {}: {e}", path.display()),
                ));
            }
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(30)).await,
        }
    }
}

async fn run(mode: Mode, config_dir: PathBuf) -> StartupResult<()> {
    match mode {
        Mode::Stdio => server(&config_dir)?.serve_stdio().await,
        Mode::Listen { path, exit_idle } => {
            let listener = Listener::bind(&path)
                .await
                .map_err(|e| (1, format!("cannot listen on {}: {e}", path.display())))?;
            let server = server(&config_dir)?;
            eprintln!("bone: listening on {}", listener.path().display());
            let stop =
                stop_signal().map_err(|e| (1, format!("cannot install signal handlers: {e}")))?;
            let (count, idle) = tokio::sync::watch::channel(0usize);
            let stopped = server.stopped();
            tokio::select! {
                r = listener.run_counted(&server, count) => r.map_err(|e| (1, format!("accept failed: {e}")))?,
                _ = wait_idle(idle, &listener), if exit_idle => {}
                _ = stop => {}
                _ = stopped => {}
            }
        }
        Mode::Tui { connect, resume } => {
            let Attached {
                conn,
                reload_core,
                path,
            } = attach(connect, &config_dir).await?;
            let tui = bone_tui::run(
                conn,
                RunOptions {
                    clipboard_executable: None,
                    cwd: cwd(),
                    config_dir: Some(config_dir),
                    resume,
                    reload_core,
                    reconnect: if reload_core { None } else { path },
                },
            );
            if let Some(why) = tui.await.map_err(|e| (1, e.to_string()))? {
                return Err((1, why));
            }
        }
        Mode::Gui { connect } => {
            let resident = connect.is_none();
            gui(attach(connect, &config_dir).await?, config_dir, resident).await?
        }
    }
    Ok(())
}

struct Attached {
    conn: Connection,
    reload_core: bool,
    path: Option<PathBuf>,
}

async fn attach(connect: Option<PathBuf>, config_dir: &Path) -> StartupResult<Attached> {
    let explicit = connect.is_some();
    let Some(path) =
        connect.or_else(|| (!private_core(|k| std::env::var_os(k))).then(default_socket_path))
    else {
        return Ok(Attached {
            conn: server(config_dir)?.connect_in_process(),
            reload_core: true,
            path: None,
        });
    };
    #[cfg(unix)]
    bone_proto::transport::own_socket_dir(&path)
        .map_err(|e| (1, format!("cannot use {}: {e}", path.display())))?;
    let conn = match bone_proto::client::connect(&path).await {
        Ok(conn) => conn,
        Err(e) if explicit => {
            return Err((1, format!("cannot connect to {}: {e}", path.display())));
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err((
                1,
                format!(
                    "another bone is running at {} that this one may not join (another \
                     user's, or an older bone run as administrator); quit it and start \
                     bone again",
                    path.display()
                ),
            ));
        }
        Err(_) => spawn_core(&path).await?,
    };
    Ok(Attached {
        conn,
        reload_core: false,
        path: Some(path),
    })
}

fn cwd() -> String {
    std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_else(|_| ".".into())
}

#[cfg(feature = "gui")]
struct ErrorsToStderr;

#[cfg(feature = "gui")]
impl log::Log for ErrorsToStderr {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "bone: {}", record.args());
    }

    fn flush(&self) {}
}

#[cfg(feature = "gui")]
async fn gui(a: Attached, config_dir: PathBuf, resident: bool) -> StartupResult<()> {
    let _ = log::set_boxed_logger(Box::new(ErrorsToStderr));
    log::set_max_level(log::LevelFilter::Error);
    let resident = resident && a.path.is_some();
    let opts = bone_gui::GuiOptions {
        cwd: cwd(),
        reconnect: if a.reload_core { None } else { a.path },
        config_dir: Some(config_dir),
    };
    bone_gui::run_with(a.conn, opts, resident)
        .await
        .map_err(|why| (1, why))
}

#[cfg(not(feature = "gui"))]
fn gui_beside() -> Option<ExitCode> {
    let exe = bone_lua::sys::current_exe().ok()?;
    let gui = exe.with_file_name(format!("bone-gui{}", std::env::consts::EXE_SUFFIX));
    if !gui.is_file() {
        return None;
    }
    let status = std::process::Command::new(&gui)
        .args(std::env::args_os().skip(1))
        .status();
    Some(match status {
        Ok(s) => ExitCode::from(s.code().unwrap_or(1) as u8),
        Err(e) => {
            eprintln!("bone: cannot start {}: {e}", gui.display());
            ExitCode::FAILURE
        }
    })
}

#[cfg(not(feature = "gui"))]
async fn gui(_: Attached, _: PathBuf, _: bool) -> StartupResult<()> {
    Err((
        2,
        "this bone was built without the GUI; build it with --features gui".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<Mode>, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn private_overrides_are_nonempty_and_core_only() {
        let names = [
            "BONE_CONFIG_DIR",
            "BONE_DATA_DIR",
            "BONE_MODEL",
            "BONE_BASE_URL",
            "BONE_API_KEY",
            "BONE_REASONING_EFFORT",
            "BONE_SYSTEM_PROMPT",
            "BONE_APPROVAL",
            "BONE_DEBUG_HTTP",
        ];
        assert!(!private_core(|_| None));
        assert!(!private_core(|_| Some("".into())));
        for name in names {
            assert!(
                private_core(|key| (key == name).then(|| "value".into())),
                "{name}"
            );
        }
        assert!(!private_core(
            |key| (key == "BONE_UNRELATED").then(|| "value".into())
        ));
    }

    #[test]
    fn args() {
        let tui = |connect: Option<&str>, resume: Option<Option<&str>>| {
            Ok(Some(Mode::Tui {
                connect: connect.map(PathBuf::from),
                resume: resume.map(|r| r.map(str::to_owned)),
            }))
        };
        assert_eq!(parse(&[]), tui(None, None));
        assert_eq!(parse(&["-r"]), tui(None, Some(None)));
        assert_eq!(
            parse(&["--resume", "abc", "--connect"]),
            tui(
                Some(default_socket_path().to_str().unwrap()),
                Some(Some("abc"))
            )
        );
        assert_eq!(parse(&["--headless"]), Ok(Some(Mode::Stdio)));
        assert_eq!(
            parse(&["--headless", "--listen", "/tmp/s"]),
            Ok(Some(Mode::Listen {
                path: "/tmp/s".into(),
                exit_idle: false
            }))
        );
        assert_eq!(
            parse(&["--listen", "--headless"]),
            Ok(Some(Mode::Listen {
                path: default_socket_path(),
                exit_idle: false
            }))
        );
        assert!(parse(&["--listen"]).is_err());
        assert!(parse(&["--headless", "-r"]).is_err());
        assert!(parse(&["--headless", "--bogus"]).is_err());
    }
}
