use bone_testkit::{Bone, Gate, Reply, Tui, json};

const TOOLS: &str = r#"
bone.tool.register { name = "web_search", run = function() return "r1\nr2\nr3\nr4\nr5\nr6\nr7" end }
bone.tool.register { name = "grep", run = function() return nil, "no such dir\nsecond" end }
"#;

fn lines(rows: &[&str]) -> String {
    rows.join("\n")
}

fn block(screen: &str, from: &str, to: &str) -> String {
    let rows: Vec<&str> = screen
        .lines()
        .skip_while(|l| *l != from)
        .skip(1)
        .take_while(|l| !l.starts_with(to))
        .collect();
    rows.join("\n").trim_matches('\n').to_owned()
}

async fn chat_block(tui: &mut Tui) -> String {
    tui.settle().await;
    block(&tui.screen(), "› go", "  Done.")
}

#[tokio::test(flavor = "multi_thread")]
async fn standard_tool_views_follow_the_detail_level() {
    let bone = Bone::setup()
        .core_lua(TOOLS)
        .reply(
            Reply::call("read_file", json!({"path": "src/main.rs"}))
                .and_call(
                    "shell",
                    json!({"command": "printf 'a\\nb\\nc\\nd\\ne\\nf\\ng\\n'"}),
                )
                .and_call("shell", json!({"command": "echo hi"}))
                .and_call("web_search", json!({"query": "rust ratatui"}))
                .and_call(
                    "edit_file",
                    json!({"path": "a.rs", "edits": [{
                        "old_string": "    old();\n}\nfn b() {}\n",
                        "new_string": "    new();\n    more();\n}\nfn d() {}\n",
                    }]}),
                )
                .and_call("grep", json!({"pattern": "foo"})),
        )
        .reply(Reply::text("Done."))
        .work_file("src/main.rs", "fn main() {\n}\nx\n")
        .work_file(
            "a.rs",
            "fn z() {}\nfn y() {}\nfn x() {}\nfn a() {\n    old();\n}\nfn b() {}\nfn c() {}\n",
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 60).await;
    tui.send("go");
    tui.wait_text("1 failed").await;
    let summary = chat_block(&mut tui).await;
    assert_eq!(
        summary,
        lines(&[
            "    Read 1 file, ran 2 shell commands, called web_search,",
            "    called grep, edited a.rs (+3 −2), 1 failed",
        ])
    );

    tui.press("ctrl+t");
    let rows = chat_block(&mut tui).await;
    assert_eq!(
        rows,
        lines(&[
            "    read_file src/main.rs (lines 1-3, 3 read)",
            "",
            "    shell printf 'a\\nb\\nc\\nd\\ne\\nf\\ng\\n'",
            "      │ a",
            "      │ b",
            "      │ ⋮ +3 terminal lines (click or ctrl+t)",
            "      │ f",
            "      ╰ g",
            "",
            "    shell echo hi",
            "      ╰ hi",
            "",
            "    web_search rust ratatui",
            "      │ r1",
            "      │ r2",
            "      │ r3",
            "      │ r4",
            "      ╰ ⋮ +3 lines (click or ctrl+t)",
            "",
            "    edit_file a.rs (+3 −2)",
            "      ⋮ +6 diff rows (click or ctrl+t)",
            "",
            "  ✕ grep foo",
            "      │ no such dir",
            "      ╰ second",
        ])
    );

    tui.press("ctrl+t");
    let full = chat_block(&mut tui).await;
    for want in [
        "    read_file src/main.rs (lines 1-3, 3 read)\n      1   fn main() {\n      2   }\n      3   x",
        "      │ c\n      │ d\n      │ e\n      │ f\n      ╰ g",
        "      │ r5\n      │ r6\n      ╰ r7",
        "    edit_file a.rs (+3 −2)\n        -     old();\n        +     new();\n        +     more();\n          }\n        - fn b() {}\n        + fn d() {}",
    ] {
        assert!(full.contains(want), "{want:?} in\n{full}");
    }
    assert!(!full.contains('⋮'), "{full}");
    assert_eq!(
        std::fs::read_to_string(bone.work_path("a.rs")).unwrap(),
        "fn z() {}\nfn y() {}\nfn x() {}\nfn a() {\n    new();\n    more();\n}\nfn d() {}\nfn c() {}\n"
    );
}

const SKILL_TOOLS: &str = r#"
bone.tool.register { name = "skill", run = function(a)
  if a.name == "nope" then return nil, "no such skill" end
  return "loaded"
end }
bone.tool.register { name = "note", run = function() return "noted" end }
"#;

const SKILL_VIEWS: &str = r#"
bone.ui.tool_views.skill = function(item, ctx)
  local name = item.arguments.name
  if not ctx.summary then return { title = "skill " .. name } end
  if item.is_error then
    return { summary = "looked for a " .. name .. " skill", many = "looked for %d skills" }
  end
  return { summary = "loaded the " .. name .. " skill", many = "loaded %d skills" }
end
bone.ui.tool_views.note = function(_, ctx)
  return ctx.summary and { summary = "took a note" } or { title = "note" }
end
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_summary_counts_calls_whose_view_gives_a_many_phrase() {
    let skill = |name: &str| ("skill", json!({ "name": name }));
    let note = || ("note", json!({}));
    let cases = [
        (
            vec![skill("money"), skill("pdf"), note(), skill("docx")],
            "    Loaded 3 skills, took a note",
        ),
        (
            vec![skill("money"), skill("pdf"), skill("money"), note(), note()],
            "    Loaded 2 skills, took a note 2 times",
        ),
        (vec![skill("money")], "    Loaded the money skill"),
        (
            vec![skill("money"), skill("money")],
            "    Loaded the money skill 2 times",
        ),
        (
            vec![skill("money"), skill("nope"), skill("pdf")],
            "    Loaded 2 skills, looked for a nope skill, 1 failed",
        ),
    ];
    for (calls, want) in cases {
        let mut calls = calls.into_iter();
        let (name, args) = calls.next().unwrap();
        let mut reply = Reply::call(name, args);
        for (name, args) in calls {
            reply = reply.and_call(name, args);
        }
        let bone = Bone::setup()
            .core_lua(SKILL_TOOLS)
            .tui_lua(SKILL_VIEWS)
            .reply(reply)
            .reply(Reply::text("Done."))
            .start()
            .await;
        let mut tui = bone.tui_sized(70, 20).await;
        tui.send("go");
        tui.wait_until(want, |s| s.lines().any(|l| l == want)).await;
        tui.wait_text("Done.").await;
        let screen = tui.screen();
        assert_eq!(
            screen
                .lines()
                .filter(|l| l.starts_with("    ") && !l.contains('›') && l.contains("oaded"))
                .count(),
            1,
            "{screen}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_lua_tool_shows_what_it_emits() {
    let bone = Bone::setup()
        .core_lua(
            r#"
            bone.tool.register { name = "build", run = function(_, ctx)
              ctx.emit("compiling")
              bone.system("sh build.sh", { cwd = ctx.cwd })
              return "all built"
            end }
            "#,
        )
        .work_file("build.sh", &hold("built"))
        .reply(Reply::call("build", json!({})))
        .reply(Reply::text("Finished."))
        .start()
        .await;
    let mut tui = bone.tui_sized(50, 20).await;
    tui.press("ctrl+t");
    tui.send("go");
    tui.wait_text("╰ compiling").await;
    release(&bone, "built");
    tui.wait_text("╰ all built").await;
}

const REPORT: &str = "Implemented `session/active` in **bone-proto** and **bone-core**.\n\nChanges:\n- Registered `SessionActive`.\n- Added request dispatch.\n- Added coverage.\n\nValidation: all checks passed.";

const SUBAGENT_TOOL: &str = r#"
bone.tool.register { name = "subagent", run = function(args, ctx)
  if args.error then return nil, args.error end
  if args.to then return "Delivered to " .. args.to .. "." end
  local info = assert(bone.session.create({
    title = args.task,
    owner = { session_id = ctx.session_id, call_id = ctx.call_id, name = args.name },
  }))
  local r, err = bone.session.run(info.session_id, args.task)
  if not r then return nil, err end
  return r.text
end }
"#;

const SUBAGENT_VIEW: &str = r#"
bone.ui.tool_views.subagent = function(item, ctx)
  local a = item.arguments
  if type(a.to) == "string" then
    if ctx.summary then return { summary = "messaged " .. a.to, many = "messaged %d agents" } end
    return { title = { { "message", "ToolName" }, { " " .. a.to, "ToolArgs" } }, output = true }
  end
  return { agent = true }
end
"#;

async fn subagent_report(width: u16) -> (Bone, Tui) {
    let bone = Bone::setup()
        .core_lua(SUBAGENT_TOOL)
        .tui_lua(SUBAGENT_VIEW)
        .reply(Reply::call(
            "subagent",
            json!({"task": "Expose active sessions", "name": "implementer"}),
        ))
        .reply(Reply::text(REPORT))
        .reply(Reply::text("Done."))
        .start()
        .await;
    let mut tui = bone.tui_sized(width, 40).await;
    tui.send("go");
    tui.wait_text("Done.").await;
    (bone, tui)
}

#[tokio::test(flavor = "multi_thread")]
async fn subagent_reports_have_a_task_header_and_a_markdown_preview() {
    let (_bone, mut tui) = subagent_report(80).await;
    tui.wait_text("✓ Expose active sessions · implementer")
        .await;
    let text = tui.screen();
    assert!(
        !text.contains("Implemented") && !text.contains('│'),
        "{text}"
    );

    tui.press("ctrl+t");
    let text = tui
        .wait_until("the report preview", |s| {
            s.contains("│ Implemented session/active in bone-proto and bone-core.")
        })
        .await;
    assert!(
        text.contains("✓ Expose active sessions · implementer"),
        "{text}"
    );
    assert!(text.contains("╰ ⋮ +"), "{text}");
    assert!(text.contains("report lines (click or ctrl+t)"), "{text}");
    assert!(!text.contains("Changes:"), "{text}");
    assert!(!text.contains("Registered SessionActive"), "{text}");
    assert!(!text.contains('`') && !text.contains("**"), "{text}");

    tui.press("ctrl+t");
    let text = tui
        .wait_until("the whole report", |s| {
            s.contains("│ • Registered SessionActive.")
        })
        .await;
    assert!(text.contains("╰ Validation: all checks passed."), "{text}");
    assert!(!text.contains("ctrl+t") && !text.contains('⋮'), "{text}");

    tui.resize(32, 40);
    let text = tui
        .wait_until("the report wrapped", |s| {
            s.contains("Validation: all checks\n      ╰ passed.")
        })
        .await;
    assert!(text.lines().all(|r| r.chars().count() <= 32), "{text}");
    assert!(text.contains("│ Implemented"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_subagent_call_shows_its_whole_report() {
    let bone = Bone::setup()
        .core_lua(SUBAGENT_TOOL)
        .tui_lua(SUBAGENT_VIEW)
        .reply(Reply::call(
            "subagent",
            json!({"name": "", "error": REPORT}),
        ))
        .reply(Reply::text("Done."))
        .start()
        .await;
    let mut tui = bone.tui_sized(80, 40).await;
    tui.send("go");
    tui.wait_text("Done.").await;
    let text = tui.screen();
    assert!(text.contains("✕ agent · failed: Implemented"), "{text}");
    assert!(!text.contains("Validation"), "{text}");

    tui.press("ctrl+t");
    let text = tui
        .wait_until("the failed report", |s| {
            s.contains("╰ Validation: all checks passed.")
        })
        .await;
    assert!(!text.contains('⋮'), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_with_output_shows_the_result_and_folds() {
    for (detail, want) in [
        ("rows", "message alpha"),
        ("summary", "    Messaged alpha, ran 1 shell command"),
    ] {
        let bone = Bone::setup()
            .core_lua(SUBAGENT_TOOL)
            .tui_lua(&format!(
                "{SUBAGENT_VIEW}\nbone.o.tool_detail = \"{detail}\""
            ))
            .reply(
                Reply::call("subagent", json!({"to": "alpha", "message": "hi"}))
                    .and_call("shell", json!({"command": "true"})),
            )
            .reply(Reply::text("Done."))
            .start()
            .await;
        let mut tui = bone.tui_sized(80, 30).await;
        tui.send("go");
        tui.wait_text("Done.").await;
        let screen = tui
            .wait_until(want, |s| s.lines().any(|l| l.contains(want)))
            .await;
        if detail == "rows" {
            assert!(screen.contains("Delivered to alpha."), "{screen}");
            assert!(!screen.contains('✓'), "{screen}");
        } else {
            assert!(!screen.contains("Delivered"), "{screen}");
        }
    }
}

fn hold(name: &str) -> String {
    format!("until [ -e {name} ]; do sleep 0.02; done")
}

fn release(bone: &Bone, name: &str) {
    std::fs::write(bone.work_path(name), "").unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_header_opens_the_running_session() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .core_lua(SUBAGENT_TOOL)
        .tui_lua(SUBAGENT_VIEW)
        .reply(Reply::call(
            "subagent",
            json!({"task": "Find callers", "name": "reviewer"}),
        ))
        .reply(Reply::text("Found three callers.").held_by(&gate))
        .reply(Reply::text("Done."))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.send("go");
    tui.wait_text("Find callers · reviewer").await;
    tui.wait_lua("#require('bone.agents').list() == 1").await;
    let parent = tui.eval("bone.chat.session().session_id");
    let child = tui.eval("require('bone.agents').list()[1].id");
    assert_ne!(parent, child);

    tui.click_text("Find callers · reviewer");
    tui.wait_lua(&format!("bone.chat.session().session_id == '{child}'"))
        .await;
    assert_eq!(tui.eval("bone.chat.session().owner.session_id"), parent);
    gate.open();
    tui.wait_text("Found three callers.").await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_summary_follows_a_running_turn() {
    let slow_read = r#"
bone.tool.register { name = "read_file", run = function(_, ctx)
  bone.system("until [ -e g0 ]; do sleep 0.02; done", { cwd = ctx.cwd })
  return "1#AB|x"
end }
"#;
    let bone = Bone::setup()
        .core_lua(slow_read)
        .reply(Reply::call("read_file", json!({"path": "x"})))
        .reply(Reply::call("shell", json!({"command": hold("g1")})))
        .reply(Reply::text("First done."))
        .reply(
            Reply::call("shell", json!({"command": hold("gc")}))
                .and_call("shell", json!({"command": hold("gd")}))
                .and_call("shell", json!({"command": hold("ge")})),
        )
        .reply(Reply::text("Second done."))
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 30).await;
    let state = |screen: &str, text: &str| -> Option<&'static str> {
        screen.lines().find_map(|l| {
            if l.starts_with(&format!("  ◌ {text}")) || l.starts_with(&format!("  · {text}")) {
                Some("running")
            } else if l == format!("    {text}") {
                Some("done")
            } else {
                None
            }
        })
    };

    tui.send("go");
    tui.wait_until("a running read", |s| {
        state(s, "Reading 1 file") == Some("running")
    })
    .await;
    release(&bone, "g0");
    let both = "Read 1 file, ran 1 shell command";
    tui.wait_until("a running shell", |s| {
        state(s, "Read 1 file · Running until [") == Some("running")
    })
    .await;
    release(&bone, "g1");
    tui.wait_until("a finished group", |s| {
        state(s, both) == Some("done") && s.contains("First done.")
    })
    .await;

    tui.send("more");
    let three = "Ran 3 shell commands";
    tui.wait_until("the first of three shells", |s| {
        state(s, "Running until [") == Some("running") && s.contains(" · 2 more")
    })
    .await;
    let finished = "(function() local n = 0 for _, i in ipairs(bone.chat.items({ kind = 'tool' })) do if i.done then n = n + 1 end end return n end)()";
    assert_eq!(tui.eval(finished), "2");
    for (gate, done) in [("gc", 3), ("gd", 4)] {
        release(&bone, gate);
        tui.wait_lua(&format!("{finished} == {done}")).await;
        let ran = done - 2;
        let running = format!(
            "Ran {ran} shell command{} · Running until [",
            if ran == 1 { "" } else { "s" }
        );
        tui.wait_until(&running, |s| state(s, &running) == Some("running"))
            .await;
    }
    release(&bone, "ge");
    tui.wait_until("three finished shells", |s| {
        state(s, three) == Some("done") && s.contains("Second done.")
    })
    .await;
    let screen = tui.screen();
    assert_eq!(state(&screen, both), Some("done"), "{screen}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_running_command_shows_what_it_is_for() {
    let bone = Bone::setup()
        .reply(
            Reply::call(
                "shell",
                json!({"command": hold("g1"), "description": "Checking all\nfiles"}),
            )
            .and_call(
                "shell",
                json!({"command": hold("g2"), "description": "Slicing the video ".repeat(9)}),
            )
            .and_call("shell", json!({"command": hold("g3"), "description": " "})),
        )
        .reply(Reply::text("All done."))
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 20).await;
    tui.send("go");
    let screen = tui.wait_text(" Checking all files").await;
    assert!(!screen.contains("until ["), "{screen}");
    assert!(!screen.contains("shell command"), "{screen}");
    release(&bone, "g1");
    let screen = tui
        .wait_until("the second goal, cut to one row", |s| {
            s.contains(" Ran 1 shell command · Slicing the video") && s.contains('…')
        })
        .await;
    assert_eq!(
        screen.lines().filter(|l| l.contains("Slicing")).count(),
        1,
        "{screen}"
    );
    release(&bone, "g2");
    tui.wait_text("Ran 2 shell commands · Running until [")
        .await;
    release(&bone, "g3");
    tui.wait_text("All done.").await;
    tui.wait_text("Ran 3 shell commands").await;
}

fn item_json(tui: &mut Tui, full: bool) -> serde_json::Value {
    let text = tui.eval(&format!(
        "bone.json.encode(bone.chat.items({{ kind = 'tool', full = {full} }})[1])"
    ));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_items_carry_live_output_timing_and_usage() {
    let bone = Bone::setup()
        .reply(Reply::call("shell", json!({"command": "sh build.sh"})).usage(1200, 30))
        .reply(Reply::text("Built."))
        .work_file(
            "build.sh",
            &format!("echo compiling a\necho compiling b\n{}\n", hold("built")),
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(50, 20).await;
    tui.press("ctrl+t");
    tui.send("go");
    let screen = tui
        .wait_until("the live output", |s| s.contains("compiling b"))
        .await;
    assert!(
        screen.contains("shell sh build.sh\n      │ compiling a\n      ╰ compiling b"),
        "{screen}"
    );
    assert!(
        screen
            .lines()
            .any(|l| l == "  ◌ shell sh build.sh" || l == "  · shell sh build.sh"),
        "{screen}"
    );

    let item = item_json(&mut tui, true);
    assert_eq!(item["live"], json!("compiling a\ncompiling b\n"));
    assert!(item["started_at"].as_u64().unwrap() > 1_700_000_000_000);
    assert_eq!(item["usage"], json!({"input": 1200, "output": 30}));
    assert!(item.get("duration_ms").is_none_or(|v| v.is_null()));
    let brief = item_json(&mut tui, false);
    assert_eq!(brief["name"], "shell");
    for field in ["live", "output", "raw_arguments"] {
        assert!(brief.get(field).is_none(), "{field} in {brief}");
    }

    release(&bone, "built");
    tui.wait_text("Built.").await;
    let item = item_json(&mut tui, true);
    assert!(item["duration_ms"].as_u64().unwrap() > 0, "{item}");
    let screen = tui.screen();
    assert!(
        screen.contains("    shell sh build.sh\n      │ compiling a\n      ╰ compiling b"),
        "{screen}"
    );
}

fn dev_server() -> Reply {
    Reply::call("shell", json!({"mode": "start", "command": "sh dev.sh"}))
}

fn dev_script() -> String {
    format!(
        "printf '\\033[32mlistening\\033[0m on 3000\\r\\n'\n{}\nstty size <&1\necho bye\n",
        hold("stop")
    )
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn shell_jobs_show_in_the_tray_and_open_in_place() {
    let bone = Bone::setup()
        .reply(dev_server())
        .reply(Reply::text("Started."))
        .reply(Reply::text("The server stopped."))
        .reply(Reply::text("Next."))
        .work_file("dev.sh", &dev_script())
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 20).await;
    tui.send("hi");
    tui.wait_text("Started.").await;
    let screen = tui.wait_text("Shells 1").await;
    assert!(screen.contains("\u{25cf} $ sh dev.sh"), "{screen}");

    tui.press("down");
    tui.type_text("review");
    assert_eq!(tui.prompt_text(), "review");
    tui.press("ctrl+u down enter");
    let screen = tui.wait_text("esc close").await;
    assert!(screen.contains("c cancel"), "{screen}");
    tui.wait_until("the shell output", |s| s.contains("\n   listening on 3000"))
        .await;
    assert!(!tui.screen().contains("\u{1b}"));

    release(&bone, "stop");
    let screen = tui
        .wait_until("the exit", |s| {
            s.contains("\n   bye") && s.contains("\u{2713} $ sh dev.sh  exit 0")
        })
        .await;
    assert!(
        screen.lines().any(|l| {
            let size: Vec<&str> = l.trim().split(' ').collect();
            l.starts_with("   ")
                && size.len() == 2
                && size[1] == "97"
                && size[0].parse::<u16>().is_ok()
        }),
        "{screen}"
    );
    tui.wait_text("The server stopped.").await;

    tui.press("escape");
    let screen = tui.wait_gone("esc close").await;
    assert!(screen.contains("$ sh dev.sh"), "{screen}");
    tui.press("escape");
    tui.wait_lua("bone.keymap.current() == 'main'").await;
    assert!(tui.screen().contains("$ sh dev.sh"));
    tui.send("next");
    tui.wait_text("Next.").await;
    tui.wait_gone("$ sh dev.sh").await;
    assert_eq!(tui.eval("#require('bone.ui.tray').rows('shells')"), "0");
}

#[tokio::test(flavor = "multi_thread")]
async fn tray_shells_belong_to_the_chat_on_screen() {
    let bone = Bone::setup()
        .reply(dev_server())
        .reply(Reply::text("Started."))
        .reply(Reply::text("The server stopped."))
        .work_file("dev.sh", &dev_script())
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 20).await;
    tui.send("hi");
    tui.wait_text("Shells 1").await;
    assert_eq!(tui.eval("#bone.processes.list()"), "1");
    let first = tui.eval("bone.chat.session().session_id");

    tui.send("/new");
    tui.wait_lua(&format!("bone.chat.session().session_id ~= '{first}'"))
        .await;
    let screen = tui.wait_gone("Shells").await;
    assert!(!screen.contains("$ sh dev.sh"), "{screen}");
    assert_eq!(tui.eval("#bone.processes.list()"), "0");

    release(&bone, "stop");
    bone.model.wait_requests(3).await;
    tui.settle().await;
    assert_eq!(tui.eval("#bone.processes.list()"), "0");
    assert_eq!(tui.eval("#require('bone.ui.tray').rows('shells')"), "0");
    let screen = tui.screen();
    assert!(!screen.contains("Shells"), "{screen}");

    tui.lua(&format!("bone.api.open_session('{first}')"));
    let screen = tui.wait_text("Shells 1").await;
    assert!(screen.contains("$ sh dev.sh"), "{screen}");
    tui.wait_text("The server stopped.").await;
    assert_eq!(tui.eval("#bone.processes.list()"), "1");
    assert_eq!(
        tui.eval("tostring(bone.processes.list()[1].running)"),
        "false"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn jobs_stream_output_and_report_how_they_end() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"
        events = {}
        bone.on("job/started", function(ev) events[#events + 1] = "start:" .. ev.name end)
        bone.on("job/finished", function(ev) events[#events + 1] = "end:" .. ev.name .. ":" .. ev.state end)
        out, err = {}, {}
        j = bone.job.start("printf 'a\\nb\\303'; sleep 0.1; printf 'c\\n' >&2; printf '\\251'; exit 3", {
          name = "t", lines = true,
          on_stdout = function(l, job) out[#out + 1] = l; seen_id = job.id end,
          on_stderr = function(l) err[#err + 1] = l end,
          on_exit = function(r, job) res = r end,
        })
        "#,
    );
    tui.wait_lua("res ~= nil").await;
    for (expr, want) in [
        ("table.concat(out, '|')", "a|bé"),
        ("table.concat(err, '|')", "c"),
        ("res.code .. res.state", "3exited"),
        ("tostring(res.stdout)", "nil"),
        ("tostring(res.stdout_bytes)", "5"),
        ("tostring(seen_id == j.id)", "true"),
        ("tostring(j:running())", "false"),
        ("j:status().state", "exited"),
        ("table.concat(events, ',')", "start:t,end:t:exited"),
    ] {
        assert_eq!(tui.eval(expr), want, "{expr}");
    }

    tui.lua(
        r#"
        k = bone.job.start({ "cat" }, { stdin = true, on_exit = function(r) kept = r end })
        k:write("hi\n")
        k:close_stdin()
        bone.job.start("cat; echo $FOO; pwd", { stdin = "xyz\n", env = { FOO = "bar" }, cwd = "/",
          on_exit = function(r) piped = r.stdout end })
        "#,
    );
    tui.wait_lua("kept ~= nil and piped ~= nil").await;
    assert_eq!(
        tui.eval("tostring(kept.stdout == 'hi\\n' and kept.code)"),
        "0"
    );
    assert_eq!(tui.eval("tostring(piped == 'xyz\\nbar\\n/\\n')"), "true");
}

#[tokio::test(flavor = "multi_thread")]
async fn jobs_cancel_time_out_and_fail() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"
        c = bone.job.start("sleep 30; echo late", { on_exit = function(r) cancelled = r end })
        t = bone.job.start("sleep 30", { timeout = 100, on_exit = function(r) timed = r end })
        f = bone.job.start({ "/nonexistent/bone-test" }, { on_exit = function(r) failed = r end })
        "#,
    );
    assert_eq!(
        tui.eval("#bone.job.list() .. ':' .. c:status().state"),
        "3:running"
    );
    tui.wait_lua("c:status().pid ~= nil").await;
    assert_eq!(tui.eval("tostring(c:cancel())"), "true");
    tui.wait_lua("cancelled ~= nil and timed ~= nil and failed ~= nil")
        .await;
    for (expr, want) in [
        ("cancelled.cancelled and cancelled.state", "cancelled"),
        ("cancelled.stdout", ""),
        ("tostring(cancelled.duration_ms < 20000)", "true"),
        ("timed.timed_out and timed.state", "timed_out"),
        ("failed.state", "failed"),
        ("tostring(c:cancel())", "false"),
    ] {
        assert_eq!(tui.eval(expr), want, "{expr}");
    }
    assert!(tui.eval("failed.error").contains("cannot run"));

    for (call, want) in [
        ("bone.job.start(42)", "shell command or an argv list"),
        ("bone.job.start({})", "argv list is empty"),
        ("bone.job.start('true', { timeout = -1 })", "timeout"),
        (
            "bone.job.start('true', { on_exit = 1 })",
            "must be a function",
        ),
    ] {
        let error = tui.eval(&format!("select(2, pcall(function() {call} end))"));
        assert!(error.contains(want), "{call}: {error}");
    }
}

const SEVEN: &str = "printf 'first\\nsecond\\nHIDDEN_MIDDLE\\nfourth\\nfifth\\nsixth\\nlast\\n'\n";
const HINT: &str = "click or ctrl+t";
const HIDDEN: &str = "HIDDEN_MIDDLE";
const TITLE: &str = "shell sh seven.sh";

fn seven_lines() -> bone_testkit::Setup {
    Bone::setup()
        .tui_lua(r#"bone.o.tool_detail = "rows""#)
        .reply(Reply::call("shell", json!({"command": "sh seven.sh"})))
        .reply(Reply::text("Seen."))
        .work_file("seven.sh", SEVEN)
}

#[tokio::test(flavor = "multi_thread")]
async fn clicking_tool_output_toggles_it_and_the_global_detail_resets_the_override() {
    let bone = seven_lines().start().await;
    let mut tui = bone.tui_sized(100, 40).await;
    tui.send("go");
    let screen = tui.wait_text("Seen.").await;
    assert!(
        screen.contains(HINT) && !screen.contains(HIDDEN),
        "{screen}"
    );

    tui.click_text(HINT);
    let screen = tui.wait_text(HIDDEN).await;
    assert!(!screen.contains(HINT), "{screen}");

    tui.click_text(TITLE);
    let screen = tui.wait_gone(HIDDEN).await;
    assert!(screen.contains(HINT), "{screen}");

    tui.lua("bone.o.tool_detail = 'full'; bone.ui.refresh()");
    let screen = tui.wait_text(HIDDEN).await;
    assert!(!screen.contains(HINT), "{screen}");
    tui.click_text(TITLE);
    tui.wait_gone(HIDDEN).await;

    tui.lua("bone.o.tool_detail = 'rows'; bone.ui.refresh()");
    tui.wait_text(HINT).await;
    tui.lua("bone.o.tool_detail = 'full'; bone.ui.refresh()");
    tui.wait_text(HIDDEN).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expanded_tool_is_expanded_in_its_own_session_only() {
    let bone = seven_lines()
        .reply(Reply::call("shell", json!({"command": "sh seven.sh"})))
        .reply(Reply::text("Seen again."))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 40).await;
    tui.send("go");
    tui.wait_text("Seen.").await;
    tui.click_text(HINT);
    tui.wait_text(HIDDEN).await;
    let first = tui.eval("bone.chat.session().session_id");

    tui.send("/new");
    tui.wait_lua(&format!("bone.chat.session().session_id ~= '{first}'"))
        .await;
    tui.send("again");
    let screen = tui.wait_text("Seen again.").await;
    assert!(
        screen.contains(HINT) && !screen.contains(HIDDEN),
        "{screen}"
    );

    tui.lua(&format!("bone.api.open_session('{first}')"));
    let screen = tui.wait_text(HIDDEN).await;
    assert!(
        !screen.contains(HINT) && screen.contains("Seen."),
        "{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_groups_follow_the_prompt_palette() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    tui.lua(
        r##"
        assert(bone.hl.get('SessionBackground').bg == bone.hl.get('InputBackground').bg)
        assert(bone.hl.get('SessionAccent').fg == bone.hl.get('Accent').fg)
        bone.hl.set('Accent', { fg = '#ff0000' })
        bone.hl.set('Dim', { dim = true })
        assert(bone.hl.get('SessionAccent').fg == '#ff0000')
        assert(bone.hl.get('SessionDim').dim)
        bone.colorscheme('ansi')
        assert(bone.hl.get('SessionTab').fg == bone.hl.get('Normal').fg)
    "##,
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_summary_click_expands_and_collapses_the_whole_group() {
    let bone = Bone::setup()
        .reply(
            Reply::call("shell", json!({"command": "echo one | tr a-z A-Z"}))
                .and_call("shell", json!({"command": "echo two | tr a-z A-Z"})),
        )
        .reply(Reply::text("Done."))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 40).await;
    tui.send("go");
    let ran = "Ran 2 shell commands";
    let screen = tui
        .wait_until("the summary", |s| {
            s.lines().any(|l| l == format!("    {ran}"))
        })
        .await;
    assert_eq!(screen.matches(ran).count(), 1, "{screen}");
    assert!(
        !screen.contains("╰ ONE") && !screen.contains("╰ TWO"),
        "{screen}"
    );

    tui.click_text(ran);
    let screen = tui
        .wait_until("both outputs", |s| {
            s.contains("╰ ONE") && s.contains("╰ TWO")
        })
        .await;
    assert!(
        screen.contains("shell echo one | tr a-z A-Z")
            && screen.contains("shell echo two | tr a-z A-Z"),
        "{screen}"
    );

    tui.click_text(ran);
    let screen = tui
        .wait_until("the summary again", |s| {
            !s.contains("╰ ONE") && !s.contains("╰ TWO")
        })
        .await;
    assert_eq!(screen.matches(ran).count(), 1, "{screen}");
}

#[cfg(unix)]
const CLOCK: &str = r#"
TEST_NOW = 1700000000000
bone.now = function() return TEST_NOW end
refreshes = {}
bone.chat.refresh_in = function(ms)
  refreshes[#refreshes + 1] = ms
end
"#;

#[cfg(unix)]
fn summary_row(screen: &str) -> String {
    screen
        .lines()
        .skip_while(|l| *l != "› go")
        .skip(1)
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .trim_start_matches("  ◌ ")
        .trim_start_matches("  · ")
        .trim()
        .to_owned()
}

#[cfg(unix)]
async fn advance(tui: &mut Tui, ms: u64) -> String {
    tui.lua(&format!("TEST_NOW = TEST_NOW + {ms}; bone.chat.redraw()"));
    tui.settle().await;
    summary_row(&tui.screen())
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_summary_types_out_on_the_clock_and_finishes_without_retyping() {
    let bone = Bone::setup()
        .tui_lua(CLOCK)
        .reply(Reply::call("shell", json!({"command": hold("g1")})))
        .reply(Reply::call("shell", json!({"command": hold("g2")})))
        .reply(Reply::text("Done."))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 20).await;
    tui.send("go");
    let first = tui
        .wait_until("the first row", |s| !summary_row(s).is_empty())
        .await;
    assert_eq!(summary_row(&first), "R");
    assert_eq!(summary_row(&tui.screen()), "R");
    let scheduled = tui.eval("table.concat(refreshes, ',')");
    assert!(scheduled.split(',').any(|ms| ms == "12"), "{scheduled}");
    assert_eq!(advance(&mut tui, 24).await, "Run");
    let row = advance(&mut tui, 1000).await;
    assert!(row.starts_with("Running until [ -e g1 ]"), "{row}");

    release(&bone, "g1");
    tui.wait_lua("#bone.chat.items({ kind = 'tool' }) == 2")
        .await;
    let row = advance(&mut tui, 0).await;
    assert!(
        row.starts_with("Ran 1 shell command · Running until [ -e g2 ]"),
        "{row}"
    );

    release(&bone, "g2");
    tui.wait_text("Done.").await;
    tui.lua("refreshes = {}");
    assert_eq!(advance(&mut tui, 0).await, "Ran 2 shell commands");
    assert_eq!(tui.eval("#refreshes"), "0");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_summary_keeps_what_finished_and_settles_once() {
    let (next, answer) = (Gate::new(), Gate::new());
    let step = |gate: &str, what: &str| {
        Reply::call("shell", json!({"command": hold(gate), "description": what}))
    };
    let bone = Bone::setup()
        .tui_lua(CLOCK)
        .reply(step("g1", "First step"))
        .reply(step("g2", "Second step").held_by(&next))
        .reply(Reply::text("Done.").held_by(&answer))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 20).await;
    let running = |s: &str, row: &str| {
        s.lines()
            .any(|l| l == format!("  ◌ {row}") || l == format!("  · {row}"))
    };
    let done = |n: usize| format!("#bone.chat.items({{ kind = 'tool', running = false }}) == {n}");

    tui.send("go");
    tui.wait_until("the first row", |s| !summary_row(s).is_empty())
        .await;
    assert_eq!(advance(&mut tui, 1000).await, "First step");

    release(&bone, "g1");
    tui.wait_lua(&done(1)).await;
    tui.wait_until("the finished step, still marked", |s| {
        running(s, "Ran 1 shell command")
    })
    .await;
    next.open();
    tui.wait_until("both steps in one row", |s| {
        running(s, "Ran 1 shell command · Second step")
    })
    .await;

    release(&bone, "g2");
    tui.wait_lua(&done(2)).await;
    tui.wait_until("both steps finished, still marked", |s| {
        running(s, "Ran 2 shell commands")
    })
    .await;
    answer.open();
    tui.wait_until("the settled row", |s| {
        s.contains("Done.") && s.lines().any(|l| l == "    Ran 2 shell commands")
    })
    .await;

    let session = tui.eval("bone.chat.session().session_id");
    let mut again = bone.tui_resuming(Some(session)).await;
    again.wait_text("    Ran 2 shell commands").await;
    assert_eq!(again.eval("#refreshes"), "0");
}

fn footer(screen: &str) -> Vec<String> {
    screen
        .lines()
        .filter(|l| l.contains("Worked for"))
        .map(|l| l.trim().to_owned())
        .collect()
}

fn statusline(screen: &str) -> String {
    screen
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .to_lowercase()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_turn_footer_comes_from_the_core_not_the_statusline() {
    let bone = Bone::setup().reply(Reply::text("old answer")).start().await;
    let mut tui = bone.tui_sized(120, 30).await;
    tui.send("old question");
    let screen = tui.wait_text("Worked for").await;
    let shown = footer(&screen);
    assert_eq!(shown.len(), 1, "{screen}");
    assert!(shown[0].contains(" · Finished at "), "{screen}");
    assert!(
        screen.find("old answer").unwrap() < screen.find("Worked for").unwrap(),
        "{screen}"
    );
    let status = statusline(&screen);
    assert!(
        status.contains("ctx") && !status.contains("worked") && !status.contains("finished at"),
        "completed timing belongs in the transcript only: {status}"
    );
    assert_eq!(tui.eval("bone.util.duration(65)"), "1m 05s");

    tui.send("/quit");
    assert_eq!(tui.quit(), Some(None));
    let mut again = bone.tui_resuming(None).await;
    let screen = again.wait_text("Worked for").await;
    assert!(screen.contains("old answer"), "{screen}");
    assert_eq!(footer(&screen), shown, "{screen}");
    let status = statusline(&screen);
    assert!(
        !status.contains("worked") && !status.contains("finished at"),
        "{status}"
    );
}

const FAN: &str = r#"
bone.config.compact = { keep = 1, auto = false }
bone.tool.register { name = "fan", run = function(_, ctx)
  local function child(title, owner)
    return assert(bone.session.create({ title = title, owner = owner }))
  end
  local first = child("child", { session_id = ctx.session_id, call_id = ctx.call_id, name = "worker" })
  assert(bone.session.run(first.session_id, "one"))
  assert(bone.session.run(first.session_id, "two"))
  local nested = child("nested", { session_id = first.session_id, call_id = "nested", name = "worker" })
  assert(bone.session.run(nested.session_id, "three"))
  return "fanned out"
end }
"#;

fn fan_turn(root: (u64, u64), children: [(u64, u64); 3], last: (u64, u64)) -> Vec<Reply> {
    let [one, two, three] = children;
    vec![
        Reply::call("fan", json!({})).usage(root.0, root.1),
        Reply::text("child one").usage(one.0, one.1),
        Reply::text("child two").usage(two.0, two.1),
        Reply::text("nested").usage(three.0, three.1),
        Reply::text("All done.").usage(last.0, last.1),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_spend_is_separate_and_scoped_to_the_root_chat() {
    let bone = Bone::setup()
        .core_lua(FAN)
        .replies(fan_turn(
            (600, 60),
            [(100, 10), (200, 20), (300, 30)],
            (400, 40),
        ))
        .reply(Reply::text("The child so far.").usage(100, 23))
        .replies(fan_turn(
            (10, 1),
            [(1000, 100), (2000, 200), (3000, 300)],
            (20, 2),
        ))
        .start()
        .await;
    let mut tui = bone.tui_sized(140, 30).await;
    tui.send("go");
    let screen = tui
        .wait_until("the root's total and its agents' spend", |s| {
            s.contains("session 1.1k") && s.contains("agents 660")
        })
        .await;
    assert!(screen.contains("ctx 400"), "{screen}");
    let first = tui.eval("bone.chat.session().session_id");

    let child = tui.eval("(function() for _, a in ipairs(require('bone.agents').list()) do if a.title == 'child' then return a.id end end end)()");
    tui.lua(&format!(
        "bone.request('session/compact', {{ session_id = '{child}' }})"
    ));
    let screen = tui.wait_text("agents 783").await;
    assert!(screen.contains("session 1.1k"), "{screen}");

    tui.send("/new");
    tui.wait_lua(&format!("bone.chat.session().session_id ~= '{first}'"))
        .await;
    tui.send("again");
    let screen = tui
        .wait_until("the second chat's own spend", |s| {
            s.contains("session 33") && s.contains("agents 6.6k")
        })
        .await;
    assert!(!screen.contains("agents 783"), "{screen}");

    tui.lua(&format!("bone.api.open_session('{first}')"));
    let screen = tui
        .wait_until("the first chat's spend", |s| s.contains("agents 783"))
        .await;
    assert!(
        screen.contains("session 1.1k") && !screen.contains("6.6k"),
        "{screen}"
    );

    let mut resumed = bone.tui_resuming(Some(first)).await;
    let screen = resumed.wait_text("session 1.1k").await;
    assert!(
        !screen.contains("agents"),
        "history is not this run's spend: {screen}"
    );
}

const AGENT_TOKENS: &str = r#"(function()
  local on, real = {}, { on = bone.on, plugin = bone.plugin, request = bone.request }
  local saved = package.loaded["bone.agents"]
  bone.on = function(event, fn) on[event] = on[event] or {}; table.insert(on[event], fn); return 0 end
  bone.plugin, bone.request = nil, function() end
  package.loaded["bone.agents"] = nil
  local ok, out = pcall(function()
    local agents = require("bone.agents")
    local function fire(event, ev) for _, fn in ipairs(on[event] or {}) do fn(ev) end end
    local owner = { session_id = "race-top", call_id = "race-call", name = "worker" }
    local function listed(turn, tokens)
      agents.hydrate({ { session_id = "race-a", cwd = "/", owner = owner,
        active = { turn_id = turn, started_at = 1, tokens = tokens } } })
    end
    local function reply(turn, input, output)
      fire("message/completed", { session_id = "race-a", turn_id = turn,
        usage = { input_tokens = input, output_tokens = output } })
    end
    local seen = {}
    local function note() seen[#seen + 1] = agents.get("race-a").tokens end
    fire("session/created", { session_id = "race-a", cwd = "/", owner = owner })
    fire("turn/started", { session_id = "race-a", turn_id = 1, started_at = 1 })
    listed(1, 110); note()
    reply(1, 100, 10); note()
    fire("turn/finished", { session_id = "race-a", turn_id = 1, outcome = { status = "completed" } })
    fire("turn/started", { session_id = "race-a", turn_id = 2, started_at = 2 })
    listed(2, 220); note()
    reply(2, 200, 20); note()
    reply(2, 300, 30); note()
    listed(2, 550); note()
    seen[#seen + 1] = agents.spend("race-top")
    return table.concat(seen, " ")
  end)
  package.loaded["bone.agents"] = saved
  bone.on, bone.plugin, bone.request = real.on, real.plugin, real.request
  return ok and out or ("error: " .. tostring(out))
end)()"#;

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_counts_each_reply_once_whichever_report_comes_first() {
    let bone = Bone::setup().start().await;
    let mut tui = bone.tui().await;
    assert_eq!(tui.eval(AGENT_TOKENS), "110 110 330 330 660 660 660");
}

const ASK_ANY_TOOL: &str = r#"
bone.hook("tool_call", function()
  bone.ask({ kind = "some_plugin_prompt", text = "?" })
end)
"#;

const ANSWERS: &str = r#"
ASKS = {}
bone.on("ask/requested", function(ev) ASKS[#ASKS + 1] = ev.ask_id end)
function answer_all()
  for _, id in ipairs(ASKS) do bone.request("ask/respond", { ask_id = id, answer = "ok" }) end
  ASKS = {}
end
"#;

#[tokio::test(flavor = "multi_thread")]
async fn the_standard_ui_shows_what_waits_for_you() {
    let bone = Bone::setup()
        .core_lua(ASK_ANY_TOOL)
        .tui_lua(ANSWERS)
        .reply(Reply::call("shell", json!({"command": "echo hi"})))
        .reply(Reply::call("shell", json!({"command": "echo hi"})))
        .reply(Reply::text("Done."))
        .reply(Reply::text("Done."))
        .start()
        .await;
    let mut tui = bone.tui_sized(140, 30).await;
    tui.wait_text("New session.").await;
    assert!(!statusline(&tui.screen()).contains("waiting"));

    tui.send("first");
    let screen = tui
        .wait_until("the chat to wait", |s| {
            statusline(s).contains("● waiting for you")
        })
        .await;
    assert!(!statusline(&screen).contains("chat waits"), "{screen}");
    let first = tui.eval("bone.chat.session().session_id");

    tui.send("/new");
    tui.wait_lua(&format!("bone.chat.session().session_id ~= '{first}'"))
        .await;
    let screen = tui
        .wait_until("the other chat to wait", |s| {
            statusline(s).contains("● 1 chat waits (ctrl+o)")
        })
        .await;
    assert!(!statusline(&screen).contains("waiting for you"), "{screen}");

    tui.send("second");
    let screen = tui
        .wait_until("both chats to wait", |s| {
            let line = statusline(s);
            line.contains("● waiting for you") && line.contains("● 1 chat waits")
        })
        .await;
    let second = tui.eval("bone.chat.session().session_id");
    assert_ne!(second, first);
    let state = |tui: &mut Tui, id: &str| {
        tui.eval(&format!("tostring(require('bone.chats').state('{id}'))"))
    };
    assert_eq!(state(&mut tui, &first), "waiting", "{screen}");
    assert_eq!(state(&mut tui, &second), "waiting", "{screen}");

    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    let screen = tui
        .wait_until("both rows to say they wait", |s| {
            s.matches("● Waiting").count() == 2
        })
        .await;
    assert!(
        screen.contains("first") && screen.contains("second"),
        "{screen}"
    );
    tui.click("prompt");
    tui.wait_lua("bone.ui.panel.focused() == nil").await;

    tui.lua("answer_all()");
    bone.model.wait_requests(4).await;
    let screen = tui
        .wait_until("the chat that was not on screen to be unread", |s| {
            statusline(s).contains("● 1 new")
        })
        .await;
    let line = statusline(&screen);
    assert!(
        !line.contains("waiting") && !line.contains("waits"),
        "{line}"
    );
    assert_eq!(state(&mut tui, &first), "unread");
    assert_eq!(state(&mut tui, &second), "nil");

    tui.press("ctrl+o ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    let screen = tui
        .wait_until("the first chat marked Done", |s| {
            s.lines().any(|l| l.contains("first") && l.contains("Done"))
        })
        .await;
    assert!(!screen.contains("● Waiting"), "{screen}");
    tui.click("prompt");

    tui.lua(&format!("require('bone.chats').seen('{first}')"));
    tui.wait_until("nothing new", |s| !statusline(s).contains("new"))
        .await;
}

const ASYNC_SUBAGENT_TOOL: &str = r#"
bone.tool.register { name = "subagent", run = function(args, ctx)
  local info = assert(bone.session.create({
    title = args.task,
    owner = { session_id = ctx.session_id, call_id = ctx.call_id, name = args.name },
  }))
  assert(bone.queue.add(info.session_id, args.task, "steer"))
  return "started " .. info.session_id
end }
"#;

#[tokio::test(flavor = "multi_thread")]
async fn running_subagents_and_timers_survive_reload_and_reopen() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .core_lua(ASYNC_SUBAGENT_TOOL)
        .reply(
            Reply::call("subagent", json!({"task": "Audit auth", "name": "alpha"}))
                .and_call("subagent", json!({"task": "Check billing", "name": "beta"}))
                .and_call("subagent", json!({"task": "Inspect logs", "name": "gamma"})),
        )
        .reply(Reply::text("Reply one.").held_by(&gate))
        .reply(Reply::text("Reply two.").held_by(&gate))
        .reply(Reply::text("Reply three.").held_by(&gate))
        .reply(Reply::text("Reply four.").held_by(&gate))
        .start()
        .await;

    let mut tui1 = bone.tui_sized(100, 30).await;
    tui1.send("launch three");
    tui1.wait_text("Agents 3").await;
    tui1.wait_lua(
        "(function() local n = 0 for _, a in ipairs(require('bone.background').rows('agents')) do if a.status == 'running' and a.started_at then n = n + 1 end end return n == 3 end)()",
    )
    .await;
    let parent = tui1.eval("bone.chat.session().session_id");
    let parent_started = tui1.eval("tostring(bone.chat.session().turn.started_at)");
    let starts_expr = "(function() local t = {} for _, a in ipairs(require('bone.background').rows('agents')) do t[#t + 1] = a.name .. '=' .. tostring(a.started_at) .. ':' .. tostring(a.status) end table.sort(t) return table.concat(t, ',') end)()";
    let before_starts = tui1.eval(starts_expr);

    tui1.reload();
    tui1.wait_text("Agents 3").await;
    tui1.wait_lua(&format!("{starts_expr} == '{before_starts}'"))
        .await;
    assert_eq!(
        tui1.eval("tostring(bone.chat.session().turn.started_at)"),
        parent_started
    );
    assert_eq!(
        tui1.eval(
            "(function() local n = 0 for _, it in ipairs(bone.chat.items({ kind = 'tool' })) do if it.name == 'subagent' then local _, st = require('bone.agents').call_state(it) if st == 'running' then n = n + 1 end end end return n end)()"
        ),
        "3"
    );

    drop(tui1);

    let mut tui2 = bone.tui_sized(100, 30).await;
    tui2.press("ctrl+o");
    tui2.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    tui2.wait_lua("#require('bone.chats').jobs() == 3").await;
    tui2.press("tab");
    let sidebar = tui2
        .wait_until("all three subagents in Processes", |s| {
            s.contains("alpha") && s.contains("beta") && s.contains("gamma")
        })
        .await;
    assert!(sidebar.contains("Processes 3"), "{sidebar}");
    tui2.press("ctrl+o");

    tui2.inner().open_session(parent.clone());
    let screen = tui2
        .wait_until("all three subagents in the reopened tray", |s| {
            s.contains("Agents 3")
                && s.contains("alpha")
                && s.contains("beta")
                && s.contains("gamma")
        })
        .await;
    assert!(screen.contains("Agents 3"), "{screen}");
    assert_eq!(
        tui2.eval("tostring(bone.chat.session().turn.started_at)"),
        parent_started
    );
    assert_eq!(tui2.eval(starts_expr), before_starts);
    assert_eq!(
        tui2.eval(
            "(function() local n = 0 for _, it in ipairs(bone.chat.items({ kind = 'tool' })) do if it.name == 'subagent' then local _, st = require('bone.agents').call_state(it) if st == 'running' then n = n + 1 end end end return n end)()"
        ),
        "3"
    );

    for _ in 0..4 {
        gate.open();
    }
    tui2.wait_lua(
        "(function() local n = 0 for _, a in ipairs(require('bone.background').rows('agents')) do if a.status == 'done' then n = n + 1 end end return n == 3 end)()",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn running_turn_and_tool_timers_survive_reopen() {
    let bone = Bone::setup()
        .reply(Reply::call(
            "shell",
            json!({"mode": "start", "command": hold("bg_done")}),
        ))
        .reply(Reply::call("shell", json!({"command": hold("fg_done")})))
        .reply(Reply::text("All finished."))
        .start()
        .await;

    let mut tui1 = bone.tui_sized(100, 24).await;
    tui1.send("start work");
    tui1.wait_text("Shells 1").await;
    tui1.wait_lua(
        "(function() local s = {} for _, it in ipairs(bone.chat.items({ kind = 'tool' })) do if it.name == 'shell' then s[#s + 1] = it end end return #s == 2 and s[1].done and not s[2].done and s[2].started_at ~= nil end)()",
    )
    .await;
    let parent = tui1.eval("bone.chat.session().session_id");
    let turn_started = tui1.eval("tostring(bone.chat.session().turn.started_at)");
    let tool_started = tui1.eval(
        "(function() for _, it in ipairs(bone.chat.items({ kind = 'tool' })) do if it.name == 'shell' and not it.done then return tostring(it.started_at) end end end)()",
    );
    assert_ne!(turn_started, "nil");
    assert_ne!(tool_started, "nil");

    drop(tui1);

    let mut tui2 = bone.tui_resuming(Some(parent)).await;
    tui2.wait_text("Shells 1").await;
    tui2.wait_lua("bone.chat.session() and bone.chat.session().running")
        .await;
    assert_eq!(
        tui2.eval("tostring(bone.chat.session().turn.started_at)"),
        turn_started
    );
    assert_eq!(
        tui2.eval(
            "(function() for _, it in ipairs(bone.chat.items({ kind = 'tool' })) do if it.name == 'shell' and not it.done then return tostring(it.started_at) end end end)()"
        ),
        tool_started
    );
    tui2.wait_lua("#require('bone.chats').jobs() == 1").await;

    release(&bone, "fg_done");
    release(&bone, "bg_done");
    tui2.wait_text("All finished.").await;
}
