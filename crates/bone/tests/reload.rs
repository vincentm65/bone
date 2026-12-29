use bone_testkit::{Bone, Reply};

const BROKEN: [&str; 4] = [
    "MARK = = 'half-typed'",
    "MARK = 'half'\nerror('boom')",
    "MARK = 'half'\nbone.o.mouse = false\nerror('broken')",
    "MARK = 'new'\nbone.on('ready', function() error('in ready') end)",
];

const KEPT: &str = "Lua reload failed, kept the previous configuration.";

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_reload_keeps_the_previous_config() {
    for broken in BROKEN {
        let bone = Bone::setup()
            .tui_lua("MARK = 'old'\nbone.keymap.set('ctrl+g', 'quit')")
            .start()
            .await;
        let mut kept = bone.tui().await;
        let mut recovered = bone.tui().await;
        assert_eq!(kept.eval("bone.o.mouse"), "true");

        bone.write_config("tui.lua", broken);
        for tui in [&mut kept, &mut recovered] {
            assert!(!tui.reload(), "{broken}");
            tui.wait_text(KEPT).await;
            assert_eq!(tui.eval("MARK"), "old", "{broken}");
            assert_eq!(tui.eval("bone.o.mouse"), "true", "{broken}");
        }
        kept.press("ctrl+g");
        assert!(kept.quit().is_some(), "{broken}: the keymap was lost");

        bone.write_config("tui.lua", "MARK = 'new'");
        assert!(recovered.reload(), "{broken}");
        recovered.wait_text("Lua configuration reloaded").await;
        assert_eq!(recovered.eval("MARK"), "new", "{broken}");
        recovered.press("ctrl+g");
        assert_eq!(recovered.quit(), None, "{broken}: the old keymap stayed");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_new_error_blocks_a_reload() {
    let bone = Bone::setup()
        .tui_lua("MARK = 'a'\nerror('late')")
        .start()
        .await;
    let mut tui = bone.tui().await;

    bone.write_config("tui.lua", "MARK = = 1\nerror('late')");
    assert!(!tui.reload());
    assert_eq!(tui.eval("MARK"), "a");

    bone.write_config("tui.lua", "MARK = 'b'\nerror('late')");
    tui.reload();
    assert_eq!(tui.eval("MARK"), "b");

    bone.write_config("tui.lua", "MARK = 'c'\n\nerror('late')");
    tui.reload();
    assert_eq!(tui.eval("MARK"), "c");
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_hooks_run_only_when_the_reload_is_taken() {
    let bone = Bone::start().await;
    let out = bone.config_path("shutdowns.txt");
    let config = |mark: &str| {
        format!(
            "MARK = '{mark}'\nbone.plugin.on_shutdown(function()\n  local f = io.open({:?}, 'a')\n  f:write('x')\n  f:close()\nend)",
            out.display().to_string()
        )
    };
    bone.write_config("tui.lua", &config("one"));
    let mut tui = bone.tui().await;

    bone.write_config("tui.lua", "error('broken')");
    assert!(!tui.reload());
    assert!(
        !out.exists(),
        "a failed reload must not shut the old config down"
    );

    bone.write_config("tui.lua", &config("two"));
    assert!(tui.reload());
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "x");
    assert_eq!(tui.eval("MARK"), "two");

    tui.shutdown();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "xx");
}

#[tokio::test(flavor = "multi_thread")]
async fn ready_after_a_reload_names_the_panels_that_were_open() {
    let bone = Bone::setup()
        .tui_lua("bone.ui.panel({ id = 'todo', lines = { 'x' } })")
        .start()
        .await;
    let mut tui = bone.tui().await;
    assert_eq!(tui.eval("#bone.ui.panel.list()"), "1");

    bone.write_config(
        "tui.lua",
        "bone.on('ready', function(d)\n  READY = tostring(d.reload) .. ':' .. table.concat(d.panels, ',')\nend)",
    );
    assert!(tui.reload());
    tui.wait_lua("READY ~= nil").await;
    assert_eq!(tui.eval("READY"), "true:todo");
    assert_eq!(tui.eval("#bone.ui.panel.list()"), "0");
}

#[tokio::test(flavor = "multi_thread")]
async fn replies_to_a_rejected_load_are_ignored() {
    let bone = Bone::setup().tui_lua("").start().await;
    let mut tui = bone.tui().await;

    bone.write_config(
        "tui.lua",
        "bone.request('session/list', {}, function() end)\nbone.defer(1, function() end)\nerror('broken')",
    );
    assert!(!tui.reload());
    tui.wait_text(KEPT).await;
    tui.settle().await;
    let screen = tui.screen();
    assert!(!screen.contains("callback"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_interrupts_unless_lua_maps_it_here() {
    let library = |defaults: &str| {
        Bone::setup()
            .config_file("library", "x\n")
            .config_file("libraries/x/tui/defaults.lua", defaults)
    };
    let cases = [
        ("no keys at all", library(""), true),
        (
            "mapped only in popups",
            library("bone.keymap.set('ctrl+c', 'dismiss', { context = 'popup' })"),
            true,
        ),
        (
            "a handler that runs",
            Bone::setup().tui_lua("bone.keymap.set('ctrl+c', function() PRESSED = 'yes' end)"),
            false,
        ),
        (
            "a handler that errors",
            Bone::setup().tui_lua("bone.keymap.set('ctrl+c', function() error('oops') end)"),
            true,
        ),
        (
            "a handler that returns false",
            Bone::setup().tui_lua("bone.keymap.set('ctrl+c', function() return false end)"),
            true,
        ),
    ];
    for (name, setup, interrupts) in cases {
        let bone = setup.start().await;
        let mut tui = bone.tui().await;
        tui.type_text("hello");
        tui.press("ctrl+c");
        assert_eq!(tui.prompt_text().is_empty(), interrupts, "{name}");
        if name == "no keys at all" {
            assert_eq!(tui.quit(), None);
            tui.press("ctrl+c ctrl+c");
            assert!(tui.quit().is_some(), "ctrl+c twice must quit");
        }
        if name == "a handler that runs" {
            assert_eq!(tui.eval("PRESSED"), "yes");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_core_reload_reports_failures_and_keeps_the_old_core() {
    let bone = Bone::setup()
        .reply(Reply::text("still works"))
        .start()
        .await;
    let good = bone.read_config("core.lua");
    let mut tui = bone.tui().await;

    bone.write_config("core.lua", &format!("{good}\nerror('bad core')"));
    tui.send("/plugins reload");
    tui.wait_text("core reload failed").await;
    tui.send("hello");
    tui.wait_text("still works").await;
    assert_eq!(bone.model.requests().len(), 1);

    bone.write_config("core.lua", &format!("{good}\nCORE_MARK = 1"));
    tui.send("/plugins reload");
    tui.wait_text("core configuration reloaded").await;
}

#[cfg(unix)]
mod live {
    use std::path::{Path, PathBuf};

    use bone_proto::client::Client;
    use bone_proto::methods::{
        AskList, AskRespond, AskRespondParams, Empty, SettingSet, SettingsSet,
    };
    use bone_testkit::{Bone, Reply, WAIT, eventually, json};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const COLS: u16 = 100;
    const ROWS: u16 = 30;

    enum Mode {
        Ground,
        Esc,
        Csi,
        Text,
        TextEsc,
        Skip,
    }

    struct Grid {
        rows: Vec<Vec<char>>,
        row: usize,
        col: usize,
        mode: Mode,
        params: String,
        pending: Vec<u8>,
    }

    fn width(c: char) -> usize {
        match c as u32 {
            0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD => 2,
            _ => 1,
        }
    }

    impl Grid {
        fn new() -> Grid {
            Grid {
                rows: vec![vec![' '; COLS as usize]; ROWS as usize],
                row: 0,
                col: 0,
                mode: Mode::Ground,
                params: String::new(),
                pending: Vec::new(),
            }
        }

        fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) {
            self.pending.extend_from_slice(bytes);
            let mut buf = std::mem::take(&mut self.pending);
            loop {
                match std::str::from_utf8(&buf) {
                    Ok(text) => {
                        for c in text.chars() {
                            self.step(c, replies);
                        }
                        return;
                    }
                    Err(e) => {
                        let valid = e.valid_up_to();
                        for c in std::str::from_utf8(&buf[..valid]).unwrap().chars() {
                            self.step(c, replies);
                        }
                        match e.error_len() {
                            None => {
                                self.pending = buf[valid..].to_vec();
                                return;
                            }
                            Some(len) => buf = buf[valid + len..].to_vec(),
                        }
                    }
                }
            }
        }

        fn step(&mut self, c: char, replies: &mut Vec<u8>) {
            match self.mode {
                Mode::Ground => match c {
                    '\x1b' => self.mode = Mode::Esc,
                    '\r' => self.col = 0,
                    '\n' => self.row = (self.row + 1).min(ROWS as usize - 1),
                    '\x08' => self.col = self.col.saturating_sub(1),
                    c if c.is_control() => {}
                    c => self.put(c),
                },
                Mode::Esc => {
                    self.mode = match c {
                        '[' => {
                            self.params.clear();
                            Mode::Csi
                        }
                        ']' | 'P' | '_' | '^' | 'X' => Mode::Text,
                        '(' | ')' | '*' | '+' | '#' => Mode::Skip,
                        _ => Mode::Ground,
                    }
                }
                Mode::Skip => self.mode = Mode::Ground,
                Mode::Csi => {
                    if ('\x40'..='\x7e').contains(&c) {
                        self.mode = Mode::Ground;
                        self.csi(c, replies);
                    } else {
                        self.params.push(c);
                    }
                }
                Mode::Text => {
                    self.mode = match c {
                        '\x07' => Mode::Ground,
                        '\x1b' => Mode::TextEsc,
                        _ => Mode::Text,
                    }
                }
                Mode::TextEsc => self.mode = Mode::Ground,
            }
        }

        fn put(&mut self, c: char) {
            let w = width(c);
            if self.col + w > COLS as usize {
                return;
            }
            self.rows[self.row][self.col] = c;
            for extra in 1..w {
                self.rows[self.row][self.col + extra] = ' ';
            }
            self.col += w;
        }

        fn csi(&mut self, fin: char, replies: &mut Vec<u8>) {
            if self.params.starts_with(['?', '<', '=', '>']) {
                return;
            }
            let nums: Vec<usize> = self
                .params
                .split(';')
                .map(|p| p.parse().unwrap_or(0))
                .collect();
            let n = |i: usize, default: usize| match nums.get(i) {
                Some(&v) if v > 0 => v,
                _ => default,
            };
            let (rows, cols) = (ROWS as usize, COLS as usize);
            match fin {
                'c' if self.params.is_empty() => replies.extend_from_slice(b"\x1b[?62;c"),
                'n' if self.params == "6" => replies.extend_from_slice(
                    format!("\x1b[{};{}R", self.row + 1, self.col + 1).as_bytes(),
                ),
                'H' | 'f' => {
                    self.row = (n(0, 1) - 1).min(rows - 1);
                    self.col = (n(1, 1) - 1).min(cols - 1);
                }
                'A' => self.row = self.row.saturating_sub(n(0, 1)),
                'B' => self.row = (self.row + n(0, 1)).min(rows - 1),
                'C' => self.col = (self.col + n(0, 1)).min(cols - 1),
                'D' => self.col = self.col.saturating_sub(n(0, 1)),
                'G' => self.col = (n(0, 1) - 1).min(cols - 1),
                'd' => self.row = (n(0, 1) - 1).min(rows - 1),
                'J' => match nums[0] {
                    0 => {
                        self.rows[self.row][self.col..].fill(' ');
                        for row in &mut self.rows[self.row + 1..] {
                            row.fill(' ');
                        }
                    }
                    1 => {
                        for row in &mut self.rows[..self.row] {
                            row.fill(' ');
                        }
                        self.rows[self.row][..=self.col].fill(' ');
                    }
                    _ => self.rows.iter_mut().for_each(|r| r.fill(' ')),
                },
                'K' => match nums[0] {
                    0 => self.rows[self.row][self.col..].fill(' '),
                    1 => self.rows[self.row][..=self.col].fill(' '),
                    _ => self.rows[self.row].fill(' '),
                },
                'X' => {
                    let end = (self.col + n(0, 1)).min(cols);
                    self.rows[self.row][self.col..end].fill(' ');
                }
                _ => {}
            }
        }

        fn text(&self) -> String {
            self.rows
                .iter()
                .map(|r| r.iter().collect::<String>().trim_end().to_owned())
                .collect::<Vec<_>>()
                .join("\n")
        }
    }

    struct Term {
        grid: Arc<Mutex<Grid>>,
        input: File,
        child: Child,
        _data: tempfile::TempDir,
    }

    impl Term {
        fn spawn(bone: &Bone, args: &[&str]) -> Term {
            let (master, slave) = bone_lua::sys::open_pty(ROWS, COLS).unwrap();
            let (master, slave) = (File::from(master), File::from(slave));
            let data = tempfile::tempdir().unwrap();
            let log = File::create(data.path().join("stderr.log")).unwrap();
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_bone"));
            cmd.args(args)
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .env("HOME", data.path())
                .env("TERM", "xterm-256color")
                .env("BONE_CONFIG_DIR", bone.config_dir())
                .env("BONE_DATA_DIR", data.path().join("data"))
                .current_dir(bone.work_dir())
                .stdin(Stdio::from(slave.try_clone().unwrap()))
                .stdout(Stdio::from(slave.try_clone().unwrap()))
                .stderr(Stdio::from(log));
            // SAFETY: the child runs only setsid and ioctl, async-signal-safe, before exec.
            unsafe {
                cmd.pre_exec(|| {
                    libc::setsid();
                    libc::ioctl(0, libc::TIOCSCTTY as _, 0);
                    Ok(())
                });
            }
            let child = cmd.spawn().unwrap();
            drop(cmd);
            drop(slave);

            let grid = Arc::new(Mutex::new(Grid::new()));
            let mut reader = master.try_clone().unwrap();
            let mut replier = master.try_clone().unwrap();
            let shared = grid.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                while let Ok(n) = reader.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut replies = Vec::new();
                    shared.lock().unwrap().feed(&buf[..n], &mut replies);
                    if !replies.is_empty() {
                        let _ = replier.write_all(&replies);
                    }
                }
            });
            Term {
                grid,
                input: master,
                child,
                _data: data,
            }
        }

        fn screen(&self) -> String {
            self.grid.lock().unwrap().text()
        }

        fn type_text(&mut self, text: &str) {
            self.input.write_all(text.as_bytes()).unwrap();
        }

        fn press(&mut self, keys: &str) {
            for key in keys.split_whitespace() {
                let bytes: Vec<u8> = match key {
                    "enter" => b"\r".to_vec(),
                    "escape" => b"\x1b".to_vec(),
                    "tab" => b"\t".to_vec(),
                    "up" => b"\x1b[A".to_vec(),
                    "down" => b"\x1b[B".to_vec(),
                    k if k.starts_with("ctrl+") && k.len() == 6 => {
                        vec![k.as_bytes()[5].to_ascii_lowercase() - b'a' + 1]
                    }
                    other => panic!("no key {other}"),
                };
                self.input.write_all(&bytes).unwrap();
            }
        }

        fn exited(&mut self) -> bool {
            self.child.try_wait().unwrap().is_some()
        }

        async fn wait_until(&mut self, what: &str, pred: impl Fn(&str) -> bool) -> String {
            let deadline = tokio::time::Instant::now() + WAIT;
            let mut tick = tokio::time::interval(Duration::from_millis(20));
            loop {
                let screen = self.screen();
                if pred(&screen) {
                    return screen;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "timed out waiting for {what}; bone has {}; the screen was:\n{screen}",
                    if self.exited() {
                        "exited"
                    } else {
                        "not exited"
                    }
                );
                tick.tick().await;
            }
        }

        async fn wait_text(&mut self, text: &str) -> String {
            self.wait_until(&format!("{text:?} on screen"), |s| s.contains(text))
                .await
        }
    }

    impl Drop for Term {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    struct Proxy {
        open: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
        to: Arc<Mutex<PathBuf>>,
    }

    impl Proxy {
        fn start(from: &Path, to: &Path) -> Proxy {
            let listener = tokio::net::UnixListener::bind(from).unwrap();
            let target = Arc::new(Mutex::new(to.to_owned()));
            let open: Arc<Mutex<Vec<_>>> = Arc::default();
            let (tasks, to) = (open.clone(), target.clone());
            tokio::spawn(async move {
                loop {
                    let (mut a, _) = listener.accept().await.unwrap();
                    let to = to.lock().unwrap().clone();
                    let task = tokio::spawn(async move {
                        let Ok(mut b) = tokio::net::UnixStream::connect(&to).await else {
                            return;
                        };
                        let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
                    });
                    tasks.lock().unwrap().push(task);
                }
            });
            Proxy { open, to: target }
        }

        fn cut(&self) {
            for task in self.open.lock().unwrap().drain(..) {
                task.abort();
            }
        }

        fn retarget(&self, to: &Path) {
            *self.to.lock().unwrap() = to.to_owned();
        }
    }

    struct Link {
        dir: tempfile::TempDir,
        front: PathBuf,
        back: PathBuf,
        proxy: Proxy,
        task: tokio::task::JoinHandle<std::io::Result<()>>,
    }

    impl Link {
        async fn new(bone: &Bone) -> Link {
            let dir = tempfile::tempdir().unwrap();
            let back = dir.path().join("core.sock");
            let task = bone.listen(&back).await;
            let front = dir.path().join("front.sock");
            let proxy = Proxy::start(&front, &back);
            Link {
                dir,
                front,
                back,
                proxy,
                task,
            }
        }

        fn open(&self, bone: &Bone) -> Term {
            let front = self.front.to_string_lossy().into_owned();
            Term::spawn(bone, &["--connect", &front])
        }

        fn drop_connection(&self) {
            self.proxy.retarget(&self.dir.path().join("missing.sock"));
            self.proxy.cut();
        }

        fn restore(&self) {
            self.proxy.retarget(&self.back);
        }

        async fn relisten(&mut self, bone: &Bone) {
            self.task.abort();
            self.back = self.dir.path().join("second.sock");
            self.task = bone.listen(&self.back).await;
        }
    }

    async fn other_client(bone: &Bone) -> Client {
        let (client, _events) = Client::new(bone.server.connect_in_process());
        client.initialize("reload-tests").await.unwrap();
        client
    }

    fn counting(bone_path: &Path) -> String {
        format!(
            "do local f = io.open({:?}, 'a') f:write('x') f:close() end",
            bone_path.display().to_string()
        )
    }

    const MARK_PROBE: &str = r#"
bone.ui.statusline = function()
  return { "mark=" .. tostring(MARK) }
end
"#;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_running_app_reloads_the_side_whose_files_changed() {
        let dir = tempfile::tempdir().unwrap();
        let tui_loads = dir.path().join("tui-loads.txt");
        let core_loads = dir.path().join("core-loads.txt");
        let tui_code = |mark: &str| format!("MARK = '{mark}'\n{}", counting(&tui_loads));
        let bone = Bone::setup()
            .config_file("ui.lua", MARK_PROBE)
            .core_lua(&counting(&core_loads))
            .tui_lua(&tui_code("one"))
            .start()
            .await;
        let mut term = Term::spawn(&bone, &[]);
        term.wait_text("mark=one").await;
        let size = |p: &Path| std::fs::read_to_string(p).unwrap_or_default().len();
        let (tui0, core0) = (size(&tui_loads), size(&core_loads));
        assert!(tui0 >= 1 && core0 >= 1);

        bone.write_config("tui.lua", &tui_code("two"));
        term.wait_text("mark=two").await;
        assert_eq!(size(&tui_loads), tui0 + 1);
        assert_eq!(size(&core_loads), core0);

        let good = bone.read_config("core.lua");
        bone.write_config("core.lua", &format!("{good}\nCORE_MARK = 2"));
        term.wait_text("core configuration reloaded").await;
        assert_eq!(size(&core_loads), core0 + 1);
        assert_eq!(size(&tui_loads), tui0 + 1);

        bone.write_config("lua/shared.lua", "return {}");
        eventually("both sides to reload for a shared file", || {
            size(&tui_loads) == tui0 + 2 && size(&core_loads) == core0 + 2
        })
        .await;

        bone.write_config("core.lua", &format!("{good}\nerror('bad core')"));
        term.wait_text("core reload failed, kept the previous configuration")
            .await;
        assert_eq!(size(&tui_loads), tui0 + 2);

        bone.write_config("tui.lua", "MARK = = 'half-typed'");
        term.wait_text("Lua reload failed, kept the previous configuration.")
            .await;
        assert!(term.screen().contains("mark=two"));
    }

    const SETTINGS_PROBE: &str = r#"
bone.ui.statusline = function()
  return { string.format("rc=%s h=%s detail=%s other=%s", tostring(RECONNECTS),
    tostring(bone.o.prompt_max_height), tostring(bone.o.tool_detail),
    tostring(bone.settings.get("other"))) }
end
"#;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reconnect_keeps_lua_overrides_and_drafts_and_applies_changed_saved_options() {
        let dir = tempfile::tempdir().unwrap();
        let loads = dir.path().join("loads.txt");
        let tui_lua = format!(
            "{}\nRECONNECTS = 0\nbone.on('server/reconnected', function() RECONNECTS = RECONNECTS + 1 end)\nbone.o.prompt_max_height = 4\nbone.o.tool_detail = 'rows'",
            counting(&loads)
        );
        let bone = Bone::setup()
            .config_file("ui.lua", SETTINGS_PROBE)
            .config_file(
                "settings.json",
                r#"{"tui": {"prompt_max_height": 7, "tool_detail": "full"}, "other": 1}"#,
            )
            .tui_lua(&tui_lua)
            .start()
            .await;
        let link = Link::new(&bone).await;
        let client = other_client(&bone).await;
        let mut term = link.open(&bone);
        term.wait_text("rc=0 h=4 detail=rows other=1").await;
        term.type_text("my draft");
        term.wait_text("my draft").await;
        let before = std::fs::read_to_string(&loads).unwrap().len();

        for (path, value, shown) in [
            ("other", json!(2), "rc=1 h=4 detail=rows other=2"),
            (
                "tui.tool_detail",
                json!("summary"),
                "rc=2 h=4 detail=summary other=2",
            ),
        ] {
            link.drop_connection();
            term.wait_text("lost the bone server").await;
            client
                .request::<SettingsSet>(SettingSet {
                    path: path.into(),
                    value,
                    session_id: None,
                })
                .await
                .unwrap();
            link.restore();
            let screen = term.wait_text(shown).await;
            assert!(screen.contains("my draft"), "{screen}");
        }
        assert_eq!(
            std::fs::read_to_string(&loads).unwrap().len(),
            before,
            "a reconnect must not reload tui.lua"
        );
    }

    const ASK_FIRST: &str = r#"
bone.hook("tool_call", function(ev)
  local answer = bone.ask({ title = "Allow " .. ev.name .. "?", options = { "allow", "deny" } })
  if answer ~= "allow" then return { deny = "The user denied this tool call." } end
end)
"#;

    const ASK_TUI: &str = r#"
SEEN = {}
POPUPS = {}
bone.on("ask/requested", function(ev)
  SEEN[#SEEN + 1] = "request:" .. ev.question.title
  POPUPS[ev.ask_id] = bone.ui.popup({ lines = { "QUESTION " .. ev.question.title } })
end)
bone.on("ask/resolved", function(ev)
  SEEN[#SEEN + 1] = "resolve:" .. tostring(ev.answer == nil)
  if POPUPS[ev.ask_id] then
    bone.ui.close(POPUPS[ev.ask_id])
    POPUPS[ev.ask_id] = nil
  end
end)
bone.on("server/reconnected", function() SEEN[#SEEN + 1] = "connected" end)
"#;

    const ASK_PROBE: &str = r#"
bone.ui.statusline = function()
  return { "seen=" .. table.concat(SEEN, "|") }
end
"#;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reconnect_reconciles_open_questions_without_duplicates() {
        let bone = Bone::setup()
            .config_file("ui.lua", ASK_PROBE)
            .core_lua(ASK_FIRST)
            .tui_lua(ASK_TUI)
            .reply(Reply::call("shell", json!({"command": "echo approved"})))
            .reply(Reply::text("all done"))
            .start()
            .await;
        let link = Link::new(&bone).await;
        let client = other_client(&bone).await;
        let mut term = link.open(&bone);
        term.wait_text("seen=").await;
        term.type_text("go");
        term.press("enter");
        term.wait_text("seen=request:Allow shell?").await;

        link.drop_connection();
        term.wait_text("lost the bone server").await;
        link.restore();
        term.wait_text("seen=request:Allow shell?|connected").await;
        assert!(term.screen().contains("QUESTION Allow shell?"));

        link.drop_connection();
        term.wait_text("lost the bone server").await;
        let asks = client.request::<AskList>(Empty {}).await.unwrap();
        assert_eq!(asks.len(), 1);
        client
            .request::<AskRespond>(AskRespondParams {
                ask_id: asks[0].ask_id,
                answer: json!("allow"),
            })
            .await
            .unwrap();
        link.restore();
        term.wait_text("seen=request:Allow shell?|connected|resolve:true|connected")
            .await;
        let screen = term.wait_text("all done").await;
        assert!(!screen.contains("QUESTION"), "{screen}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_restarted_server_gives_the_session_back_to_the_tui() {
        let mut bone = Bone::setup()
            .reply(Reply::text("first answer"))
            .start()
            .await;
        let mut link = Link::new(&bone).await;
        let mut term = link.open(&bone);
        term.wait_text("Message bone").await;
        term.type_text("before the restart");
        term.press("enter");
        term.wait_text("first answer").await;

        link.drop_connection();
        link.task.abort();
        bone.model.push(Reply::text("after the restart"));
        bone.restart();
        link.relisten(&bone).await;
        link.restore();
        let screen = term.wait_text("reconnected to the bone server").await;
        assert!(screen.contains("Message bone"));
        term.wait_text("first answer").await;
        term.wait_text("before the restart").await;

        term.type_text("and now");
        term.press("enter");
        term.wait_text("after the restart").await;
        let sent = bone.model.requests();
        assert_eq!(sent.len(), 2);
        assert!(sent[1].to_string().contains("before the restart"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reload_leaves_the_open_sidebar_and_shown_panels_on_screen() {
    let answer = "Before it.\n\n~/.bone/plugins/tmp-sizes\n\nAfter it.";
    let bone = Bone::setup().reply(Reply::text(answer)).start().await;
    let mut tui = bone.tui().await;
    tui.send("hello");
    tui.wait_text("After it.").await;
    tui.wait_lua("bone.chat.session().session_id ~= nil").await;
    let chat = tui.eval("bone.chat.session().session_id");
    bone.write_config(
        "plugins/tmp-sizes/view.lua",
        "return { inline = true, run = 'echo x', view = function(_, out) \
         return { kind = 'text', text = 'read ' .. out:match('%w+') } end }",
    );
    bone.write_config(
        "plugins/tmp-sizes/ui.lua",
        &format!("require('bone.show')('{chat}')"),
    );
    tui.lua("bone.plugin.load('tmp-sizes')");
    tui.wait_text("read x").await;

    tui.press("ctrl+o");
    tui.wait_text("Active 1").await;
    tui.type_text("hel");
    tui.wait_text("⌕ hel").await;
    let sidebar = format!("{:?}", tui.area("panel:sessions"));
    assert!(tui.reload());
    let screen = tui.screen();
    assert!(screen.contains("read x"), "{screen}");
    assert!(screen.contains("Active 1"), "{screen}");
    assert!(screen.contains("⌕ hel"), "{screen}");
    assert_eq!(format!("{:?}", tui.area("panel:sessions")), sidebar);
    assert_eq!(tui.eval("bone.ui.panel.focused()"), "sessions");

    tui.press("esc");
    tui.press("esc");
    assert_eq!(tui.eval("tostring(bone.ui.panel.focused())"), "nil");
    assert!(tui.reload());
    assert!(tui.screen().contains("Active 1"));
    assert_eq!(tui.eval("tostring(bone.ui.panel.focused())"), "nil");

    tui.resize(60, 30);
    tui.press("ctrl+o");
    tui.wait_text("Processes").await;
    assert!(tui.reload());
    let screen = tui.screen();
    assert!(screen.contains("Processes"), "{screen}");
    tui.press("ctrl+o");
    tui.wait_gone("Processes").await;
    assert!(tui.reload());
    assert!(
        !tui.screen().contains("Processes"),
        "a closed one stays closed"
    );
}
