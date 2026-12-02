use bone_proto::client::Client;
use bone_proto::methods::*;
use bone_testkit::{Area, Bone, Gate, Reply, Setup, Tui};

const BLANK: &str = r#"
local actions = {}
for k, v in pairs(bone.ui.actions) do actions[k] = v end
bone.ui.clear()
for k, v in pairs(actions) do bone.ui.actions[k] = v end
bone.ui.divider = function() return {} end
"#;

const CLOCK: &str = "local real = os.time
OFFSET = 0
os.time = function(t) if t then return real(t) end return real() + OFFSET end";

fn blank() -> Setup {
    Bone::setup().tui_lua(BLANK)
}

fn blank_with(extra: &str) -> Setup {
    Bone::setup().tui_lua(&format!("{BLANK}\n{extra}"))
}

async fn rpc(bone: &Bone) -> Client {
    let (client, _events) = Client::new(bone.server.connect_in_process());
    client.initialize("panels-tests").await.unwrap();
    client
}

async fn chat(bone: &Bone, text: &str, answer: &str) -> Tui {
    let mut tui = bone.tui_sized(100, 24).await;
    tui.send(text);
    tui.wait_text(answer).await;
    tui
}

fn session_id(tui: &mut Tui) -> String {
    tui.eval("bone.chat.session().session_id")
}

fn sidebar(tui: &mut Tui) -> String {
    let width = tui.area("panel:sessions").map_or(0, |a| a.width as usize);
    tui.screen()
        .lines()
        .map(|line| line.chars().take(width).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

async fn wait_sidebar(tui: &mut Tui, what: &str, pred: impl Fn(&str) -> bool) -> String {
    let mut shown = String::new();
    for _ in 0..500 {
        shown = sidebar(tui);
        if pred(&shown) {
            return shown;
        }
        tui.settle().await;
    }
    panic!(
        "timed out waiting for {what} in the sidebar:\n{shown}\nscreen:\n{}",
        tui.screen()
    );
}

fn row_of<'a>(screen: &'a str, text: &str) -> &'a str {
    screen
        .lines()
        .find(|line| line.contains(text))
        .unwrap_or_else(|| panic!("no row with {text:?} in:\n{screen}"))
}

fn within(areas: &[(String, Area)], width: u16, height: u16) {
    for (name, a) in areas {
        assert!(
            a.x + a.width <= width && a.y + a.height <= height,
            "{name} {a:?} outside {width}x{height}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_sections_follow_what_chats_are_doing() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::text("answer one"))
        .reply(Reply::text("answer two").held_by(&gate))
        .start()
        .await;
    let mut a = chat(&bone, "first chat", "answer one").await;
    a.lua(CLOCK);
    let mut b = bone.tui_sized(100, 24).await;
    b.send("second chat");
    b.wait_requests(&bone, 2).await;

    a.press("ctrl+o");
    // A running chat stays in Active, with a spinner and a live clock.
    let side = wait_sidebar(&mut a, "a running chat", |s| {
        s.contains("Active 2")
            && s.lines()
                .any(|l| l.contains("second chat") && l.contains("0:"))
    })
    .await;
    assert!(
        row_of(&side, "first chat").contains("now"),
        "a finished chat shows its age:\n{side}"
    );
    let running = row_of(&side, "second chat");
    assert!(
        running.contains("0:0"),
        "a running chat shows a live clock:\n{side}"
    );
    assert!(!side.contains("Done"), "{side}");

    gate.open();
    let side = wait_sidebar(&mut a, "the chat to finish", |s| {
        s.contains("Active 2")
            && s.lines()
                .any(|l| l.contains("second chat") && l.contains("Done"))
    })
    .await;
    assert!(
        row_of(&side, "second chat").contains("Done"),
        "a chat that finished elsewhere says so:\n{side}"
    );

    a.lua("OFFSET = 7200");
    let side = wait_sidebar(&mut a, "both chats to age into Archived", |s| {
        s.contains("Archived 2") && !s.contains("Active")
    })
    .await;
    assert!(
        !side.contains("second chat"),
        "the archive starts folded:\n{side}"
    );
    a.lua("bone.ui.sessions_archive_after = 1e10");
    let side = wait_sidebar(&mut a, "a long review window", |s| {
        s.contains("Active 2") && !s.contains("Archived")
    })
    .await;
    assert!(side.contains("second chat"), "{side}");
    a.lua("bone.ui.sessions_archive_after = nil");
    wait_sidebar(&mut a, "the default window again", |s| {
        s.contains("Archived 2") && !s.contains("Active")
    })
    .await;

    a.click_text("Archived 2");
    let side = wait_sidebar(&mut a, "the archive to unfold", |s| {
        s.contains("second chat")
    })
    .await;
    assert!(side.contains("first chat"), "{side}");

    a.click_text("second chat");
    a.wait_until("the clicked chat to open", |s| s.contains("answer two"))
        .await;
    assert_eq!(a.context(), "main");
    assert_eq!(session_id(&mut a), session_id(&mut b));
    assert!(a.screen().contains("› second chat"));
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_pins_in_the_core_for_every_window() {
    let bone = Bone::setup()
        .reply(Reply::text("answer one"))
        .reply(Reply::text("answer two"))
        .start()
        .await;
    let mut a = chat(&bone, "first chat", "answer one").await;
    let mut b = chat(&bone, "second chat", "answer two").await;
    let client = rpc(&bone).await;
    let pinned = |list: Vec<bone_proto::types::SessionInfo>| {
        list.into_iter()
            .filter(|s| s.pinned)
            .filter_map(|s| s.title)
            .collect::<Vec<_>>()
    };

    a.press("ctrl+o");
    wait_sidebar(&mut a, "both chats", |s| {
        s.contains("Active 2") && s.contains("second chat")
    })
    .await;
    a.press("ctrl+t");
    let side = wait_sidebar(&mut a, "a pinned chat", |s| s.contains("Pinned 1")).await;
    assert!(side.contains("Active 1"), "{side}");
    let list = client.request::<SessionList>(Empty {}).await.unwrap();
    assert_eq!(pinned(list), ["first chat"]);

    b.press("ctrl+o");
    let side = wait_sidebar(&mut b, "the pin in another window", |s| {
        s.contains("Pinned 1")
    })
    .await;
    assert!(side.contains("Active 1"), "{side}");
    let first = session_id(&mut a);
    let second = session_id(&mut b);
    assert_ne!(first, second);

    b.lua(&format!(
        "bone.request('session/set', {{ session_id = '{second}', pinned = true }})"
    ));
    wait_sidebar(&mut a, "both pinned", |s| s.contains("Pinned 2")).await;
    assert!(!sidebar(&mut a).contains("Active"));

    a.press("ctrl+t");
    let side = wait_sidebar(&mut a, "one unpinned", |s| {
        s.contains("Pinned 1") && s.contains("Active 1")
    })
    .await;
    assert!(
        row_of(&side, "Pinned 1") != row_of(&side, "Active 1"),
        "{side}"
    );
    let list = client.request::<SessionList>(Empty {}).await.unwrap();
    assert_eq!(pinned(list), ["second chat"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_archives_in_the_core() {
    let bone = Bone::setup()
        .reply(Reply::text("answer one"))
        .reply(Reply::text("answer two"))
        .start()
        .await;
    let mut a = chat(&bone, "first chat", "answer one").await;
    let mut b = chat(&bone, "second chat", "answer two").await;
    let client = rpc(&bone).await;
    let archived = |list: Vec<bone_proto::types::SessionInfo>| {
        list.into_iter()
            .filter(|s| s.archived)
            .filter_map(|s| s.title)
            .collect::<Vec<_>>()
    };

    a.press("ctrl+o");
    wait_sidebar(&mut a, "both chats", |s| s.contains("Active 2")).await;
    a.press("ctrl+a");
    let side = wait_sidebar(&mut a, "an archived chat", |s| s.contains("Archived 1")).await;
    assert!(side.contains("Active 1"), "{side}");
    let list = client.request::<SessionList>(Empty {}).await.unwrap();
    assert_eq!(archived(list), ["first chat"]);

    let second = session_id(&mut b);
    a.lua(&format!("require('bone.chats').archive('{second}')"));
    let side = wait_sidebar(&mut a, "two archived chats", |s| s.contains("Archived 2")).await;
    assert!(!side.contains("Active"), "{side}");
    let list = client.request::<SessionList>(Empty {}).await.unwrap();
    assert_eq!(archived(list).len(), 2);

    a.click_text("Archived 2");
    wait_sidebar(&mut a, "the archive to unfold", |s| {
        s.contains("second chat")
    })
    .await;

    b.press("ctrl+o");
    wait_sidebar(&mut b, "the archive in another window", |s| {
        s.contains("Archived 2")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_never_archives_a_pinned_chat() {
    let bone = Bone::setup().reply(Reply::text("answer one")).start().await;
    let mut a = chat(&bone, "first chat", "answer one").await;
    let client = rpc(&bone).await;
    a.press("ctrl+o");
    wait_sidebar(&mut a, "the chat", |s| s.contains("Active 1")).await;
    a.press("ctrl+t");
    wait_sidebar(&mut a, "the pin", |s| s.contains("Pinned 1")).await;
    a.press("ctrl+a");
    a.settle().await;
    let list = client.request::<SessionList>(Empty {}).await.unwrap();
    assert!(list.iter().all(|s| !s.archived), "{list:?}");
    let side = sidebar(&mut a);
    assert!(
        side.contains("Pinned 1") && !side.contains("Archived"),
        "{side}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_search_opens_a_chat_and_keeps_its_state() {
    let bone = Bone::setup()
        .reply(Reply::text("answer one"))
        .reply(Reply::text("answer two"))
        .reply(Reply::text("answer three"))
        .start()
        .await;
    let mut a = chat(&bone, "first chat", "answer one").await;
    let mut b = chat(&bone, "second chat", "answer two").await;
    let first = session_id(&mut a);

    b.press("ctrl+o");
    b.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    assert_eq!(b.context(), "panel");
    let side = wait_sidebar(&mut b, "both chats", |s| {
        s.contains("second chat") && s.contains("first chat")
    })
    .await;
    assert!(side.contains("⌕ search"), "{side}");

    b.type_text("firs");
    let side = wait_sidebar(&mut b, "the filter", |s| s.contains("⌕ firs")).await;
    assert!(
        side.contains("first chat") && !side.contains("second chat"),
        "{side}"
    );

    b.press("enter");
    b.wait_lua(&format!("bone.chat.session().session_id == '{first}'"))
        .await;
    assert_eq!(b.context(), "main");
    let screen = b.wait_text("answer one").await;
    assert!(screen.contains("› first chat"), "{screen}");
    assert_eq!(
        b.eval("bone.chat.item(1).text .. '|' .. bone.chat.item(2).text"),
        "first chat|answer one"
    );

    b.send("next");
    b.wait_text("answer three").await;
    let requests = bone.model.requests();
    let sent = requests.last().unwrap()["messages"].to_string();
    assert!(
        sent.contains("first chat") && sent.contains("answer one") && sent.contains("next"),
        "{sent}"
    );
    assert!(!sent.contains("second chat"), "{sent}");

    b.send("/new");
    b.wait_lua("bone.chat.session().new == true").await;
    b.press("ctrl+o");
    b.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    // Esc would clear the search first: leave by clicking the prompt.
    b.click("prompt");
    b.wait_lua("bone.ui.panel.focused() == nil").await;
    assert_eq!(b.context(), "main");
    b.press("ctrl+o tab tab");
    b.click("prompt");
    b.wait_lua("bone.ui.panel.focused() == nil").await;
    assert!(
        sidebar(&mut b).contains("filter: firs"),
        "the search outlives a refocus:\n{}",
        b.screen()
    );

    b.press("ctrl+o ctrl+o ctrl+o");
    let side = wait_sidebar(&mut b, "a fresh sidebar", |s| {
        s.contains("second chat") && s.contains("⌕ search")
    })
    .await;
    assert!(side.contains("first chat"), "{side}");
    // The sidebar's row, not the new chat's "continue" line.
    let row = side
        .lines()
        .position(|l| l.contains("second chat"))
        .unwrap();
    b.click_at(4, row as u16);
    b.wait_lua(&format!(
        "bone.chat.session().session_id ~= '{first}' and not bone.chat.session().new"
    ))
    .await;
    assert_eq!(b.context(), "main");
    b.wait_text("answer two").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_times_read_as_ages_and_dates() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    let at = |seconds: &str| format!("require('bone.chats').timestamp(os.time() - {seconds})");
    for (age, want) in [
        ("5", "now"),
        ("300", "5m ago"),
        ("10800", "3h ago"),
        ("172800", "2d ago"),
    ] {
        assert_eq!(tui.eval(&at(age)), want, "{age} seconds ago");
    }
    assert_eq!(tui.eval("require('bone.chats').timestamp(0)"), "");
    assert_eq!(
        tui.eval("require('bone.chats').timestamp(1700049600)"),
        "Nov 15 2023"
    );
    assert_eq!(tui.eval("require('bone.chats').ago(os.time() - 300)"), "5m");
    assert_eq!(
        tui.eval("require('bone.chats').clock(14 * 60 + 5)"),
        "14:05"
    );
    assert_eq!(tui.eval("require('bone.chats').clock(3750)"), "1:02:30");
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_keeps_to_the_screen_beside_the_composer() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.wait_text("New session.").await;
    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    for (width, height) in [(100, 24), (120, 30)] {
        tui.resize(width, height);
        let side = tui.area("panel:sessions").unwrap();
        let prompt = tui.area("prompt").unwrap();
        let chat = tui.area("chat").unwrap();
        assert_eq!((side.x, side.y, side.height), (0, 0, height));
        assert_eq!(prompt.x, side.x + side.width + 1);
        assert_eq!(chat.x, side.width + 1);
        within(&tui.areas(), width, height);
    }
    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.get('sessions') == nil").await;
    assert_eq!(tui.area("prompt").unwrap().x, 0);
    assert!(tui.area("panel:sessions").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_width_comes_from_settings_and_stays_clear_of_the_chat() {
    let bone = Bone::setup()
        .tui_lua("bone.ui.sessions_width = 60")
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    assert_eq!(tui.area("panel:sessions").unwrap().width, 60);
    assert_eq!(tui.area("chat").unwrap().x, 61);

    tui.resize(70, 24);
    let side = tui.area("panel:sessions").unwrap();
    let chat = tui.area("chat").unwrap();
    assert!(chat.width >= 8, "{chat:?}");
    assert_eq!(chat.x, side.width + 1);

    tui.resize(100, 24);
    assert_eq!(tui.area("panel:sessions").unwrap().width, 60);
    let edge = tui.area("panel:sessions").unwrap().width;
    tui.click_at(edge, 5);
    tui.screen();
    assert_eq!(tui.eval("bone.state.load('sessions-width').width"), "60");
    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.get('sessions') == nil").await;

    tui.lua("bone.state.save('sessions-width', { width = 33 })");
    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    assert_eq!(tui.area("panel:sessions").unwrap().width, 33);
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_resizes_by_dragging_its_edge() {
    let bone = Bone::setup()
        .tui_lua("bone.ui.sessions_width = 60")
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    tui.lua("overlay = bone.ui.popup({ row = 4, col = 55, width = 30, height = 4, lines = {} })");
    for (overlay, to, want) in [
        (true, 72, 60),
        (false, 72, 72),
        (false, 99, 79),
        (false, 40, 40),
        (false, 5, 20),
    ] {
        if !overlay && tui.eval("bone.ui.is_open(overlay)") == "true" {
            tui.lua("bone.ui.close(overlay)");
        }
        let edge = tui.area("panel:sessions").unwrap().width;
        tui.drag((edge, 5), (to, 5));
        let side = tui.area("panel:sessions").unwrap();
        assert_eq!(side.width, want, "dragging to {to}, overlay {overlay}");
        assert_eq!(tui.area("chat").unwrap().x, want + 1);
    }
    tui.screen();
    assert_eq!(tui.eval("bone.state.load('sessions-width').width"), "20");

    tui.drag((50, 5), (30, 5));
    assert_eq!(tui.area("panel:sessions").unwrap().width, 20);

    let mut again = bone.tui_sized(100, 24).await;
    again.press("ctrl+o");
    again
        .wait_lua("bone.ui.panel.focused() == 'sessions'")
        .await;
    assert_eq!(again.area("panel:sessions").unwrap().width, 20);
}

#[tokio::test(flavor = "multi_thread")]
async fn docked_panels_resize_by_dragging_their_border() {
    let bone = blank_with(
        r#"
        local rows = {}
        for i = 1, 20 do rows[i] = "row " .. i end
        bone.ui.panel.open({ id = "notes", size = 12, lines = rows })
        bone.ui.panel.open({ id = "head", dock = "top", size = 3, lines = { "h1", "h2", "h3" } })
        "#,
    )
    .start()
    .await;
    let mut tui = bone.tui_sized(60, 30).await;
    let notes = |tui: &mut Tui| tui.area("panel:notes").unwrap();
    let head = |tui: &mut Tui| tui.area("panel:head").unwrap();
    assert_eq!((notes(&mut tui).x, notes(&mut tui).width), (48, 12));
    assert_eq!(head(&mut tui).height, 3);

    tui.drag((47, 15), (40, 15));
    assert_eq!((notes(&mut tui).x, notes(&mut tui).width), (41, 19));
    assert_eq!(tui.area("chat").unwrap().width, 40);
    tui.drag((10, 3), (10, 12));
    assert_eq!(head(&mut tui).height, 12);

    tui.drag((30, 15), (20, 15));
    tui.drag((5, 15), (5, 18));
    assert_eq!(notes(&mut tui).width, 19);
    assert_eq!(head(&mut tui).height, 12);

    tui.drag((40, 15), (58, 15));
    assert_eq!(notes(&mut tui).width, 10);
    tui.drag((10, 12), (10, 1));
    assert_eq!(head(&mut tui).height, 10);
    tui.screen();
    assert_eq!(tui.eval("bone.state.load('dock-cells.notes')"), "10");
    assert_eq!(tui.eval("bone.state.load('dock-cells.head')"), "10");

    tui.drag((49, 15), (30, 15));
    tui.drag((10, 10), (10, 14));
    assert_eq!(notes(&mut tui).width, 29);
    assert_eq!(head(&mut tui).height, 14);
    let mut again = bone.tui_sized(60, 30).await;
    assert_eq!(notes(&mut again).width, 29);
    assert_eq!(head(&mut again).height, 14);
}

async fn assert_sidebar_painted(tui: &mut Tui, what: &str) {
    let bg = tui.eval("bone.hl.get('SessionBackground').bg");
    let side = tui.area("panel:sessions").unwrap();
    assert_eq!((side.y, side.height), (0, 24), "{what}");
    let cells = tui.cells();
    for y in side.y..side.y + side.height {
        for x in side.x..side.x + side.width {
            assert_eq!(
                cells[y as usize][x as usize].1, bg,
                "{what}: cell ({x}, {y})"
            );
        }
    }
    assert_ne!(
        cells[0][(side.width + 1) as usize].1,
        bg,
        "{what}: beside the sidebar"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_background_fills_both_tabs() {
    for background in [None, Some("#102030")] {
        let bone = match background {
            Some(bg) => Bone::setup().tui_lua(&format!("bone.ui.sessions_background = '{bg}'")),
            None => Bone::setup()
                .tui_lua("bone.ui.sessions_background = (bone.hl.get('InputBackground') or {}).bg"),
        }
        .start()
        .await;
        let mut tui = bone.tui_sized(100, 24).await;
        tui.press("ctrl+o");
        tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
        if let Some(bg) = background {
            assert_eq!(tui.eval("bone.hl.get('SessionBackground').bg"), bg);
        }
        assert_sidebar_painted(&mut tui, "chats, focused").await;
        tui.press("escape");
        assert_sidebar_painted(&mut tui, "chats, unfocused").await;
        tui.press("ctrl+o tab");
        tui.wait_text("nothing running in the background").await;
        assert_sidebar_painted(&mut tui, "processes, focused").await;
        tui.press("escape");
        assert_sidebar_painted(&mut tui, "processes, unfocused").await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_scrolls_a_long_history_and_formats_only_what_is_in_view() {
    let bone = Bone::start().await;
    let client = rpc(&bone).await;
    for i in 1..=900 {
        let info = client
            .request::<SessionCreate>(SessionCreateParams::default())
            .await
            .unwrap();
        client
            .request::<SessionSet>(SessionSetParams {
                session_id: info.session_id,
                title: Some(format!("conversation {i}")),
                archived: Some(true),
                ..Default::default()
            })
            .await
            .unwrap();
    }
    let mut tui = bone.tui_sized(100, 24).await;
    tui.wait_text("New session.").await;
    tui.lua(
        "FORMATS = 0
         local truncate = bone.text.truncate
         bone.text.truncate = function(...) FORMATS = FORMATS + 1 return truncate(...) end",
    );
    tui.press("ctrl+o");
    wait_sidebar(&mut tui, "the archive header", |s| {
        s.contains("Archived 900")
    })
    .await;
    tui.click_text("Archived 900");
    wait_sidebar(&mut tui, "the archive to unfold", |s| {
        s.contains("conversation")
    })
    .await;
    assert!(
        tui.eval("bone.ui.panel.get('sessions'):info().rows")
            .parse::<usize>()
            .unwrap()
            >= 900
    );
    tui.lua("FORMATS = 0");
    tui.screen();
    let formats = tui.eval("FORMATS").parse::<usize>().unwrap();
    assert!(formats <= 30, "{formats} rows formatted for a 24-row view");

    let first_view = sidebar(&mut tui);
    tui.press("end");
    let last_view = wait_sidebar(&mut tui, "the end of the list", |s| s != first_view).await;
    assert!(last_view.contains("conversation"), "{last_view}");
    let top = tui.eval("bone.ui.panel.get('sessions'):info().top");
    assert_ne!(top, "0");

    tui.press("tab");
    tui.wait_text("nothing running in the background").await;
    tui.press("tab");
    wait_sidebar(&mut tui, "the chats page", |s| s.contains("conversation")).await;
    assert_eq!(tui.eval("bone.ui.panel.get('sessions'):info().top"), top);

    tui.press("home");
    wait_sidebar(&mut tui, "the top of the list", |s| {
        s.contains("Archived 900")
    })
    .await;
    tui.lua("bone.ui.panel.get('sessions'):scroll('top')");
    let side = wait_sidebar(&mut tui, "the search box", |s| s.contains("⌕ search")).await;
    assert!(side.contains("Archived 900"), "{side}");
    assert_eq!(tui.eval("bone.ui.panel.get('sessions'):info().top"), "0");
}

#[tokio::test(flavor = "multi_thread")]
async fn default_ui_fits_narrow_screens() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::text("answer one").usage(500, 100).held_by(&gate))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 12).await;
    tui.send("go");
    tui.wait_requests(&bone, 1).await;
    let wide = tui.wait_text("thinking").await;
    assert!(wide.contains("ctx 0 · session 0 · cache 0% ·"), "{wide}");
    tui.resize(24, 12);
    let narrow = tui.screen();
    assert!(narrow.contains("esc stop"), "{narrow}");
    assert!(narrow.contains("› Message bone…"), "{narrow}");
    assert!(narrow.lines().all(|l| l.chars().count() <= 24), "{narrow}");
    assert!(!narrow.contains("cache"), "{narrow}");

    gate.open();
    tui.wait_text("answer one").await;
    let narrow = tui.screen();
    assert!(narrow.contains("fake · ctx 500"), "{narrow}");
    assert!(narrow.lines().all(|l| l.chars().count() <= 24), "{narrow}");
    tui.resize(100, 12);
    let wide = tui.screen();
    assert!(
        wide.contains("fake · ctx 500 · session 600 · cache 0%"),
        "{wide}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn windows_anchor_stack_and_update_without_taking_focus() {
    let bone = blank().start().await;
    let mut tui = bone.tui_sized(20, 5).await;
    tui.lua("info = bone.ui.win({ anchor = 'prompt', lines = { 'INFO' } })");
    assert_eq!(tui.context(), "main");
    tui.type_text("hi");
    assert_eq!(tui.prompt_text(), "hi");
    assert_eq!(tui.screen(), "\n\n\nINFO\nhi");

    tui.lua("bone.ui.update(info, { lines = { 'INFO 2' }, col = -1 })");
    assert_eq!(tui.screen(), "\n\n\n              INFO 2\nhi");
    tui.lua("top = bone.ui.win({ anchor = 'prompt', z = 5, col = -1, lines = { 'OVER' } })");
    assert_eq!(tui.screen(), "\n\n\n              INOVER\nhi");
    tui.lua("bone.ui.update(top, { z = -1 })");
    assert_eq!(tui.screen(), "\n\n\n              INFO 2\nhi");
    assert_eq!(tui.eval("bone.ui.is_open(top)"), "true");
    tui.lua("bone.ui.close(top); bone.ui.close(info)");
    assert_eq!(tui.eval("bone.ui.is_open(top)"), "false");
    assert_eq!(tui.eval("bone.ui.update(top, {})"), "false");
    assert_eq!(tui.screen(), "\n\n\n\nhi");

    tui.lua("bone.ui.win({ anchor = 'chat', row = 0, col = 0, lines = { 'C' } })");
    assert!(tui.screen().starts_with("C\n"));
    let err = tui.eval("select(2, pcall(bone.ui.win, { anchor = 'nowhere', lines = {} }))");
    assert!(err.contains("unknown anchor"), "{err}");
    assert_eq!(tui.context(), "main");
}

#[tokio::test(flavor = "multi_thread")]
async fn layout_orders_rows_and_takes_any_region() {
    let bone = blank().start().await;
    let mut tui = bone.tui_sized(20, 7).await;
    tui.lua(
        "bone.ui.statusline = function() return 'STATUS' end
         bone.ui.regions.bar = { size = 1, render = function() return { 'BAR' } end }
         bone.ui.layout = { 'statusline', 'bar', 'prompt', 'chat' }",
    );
    tui.type_text("typed");
    assert_eq!(tui.screen(), "STATUS\nBAR\ntyped\n\n\n\n");
    let areas = tui.areas();
    let names: Vec<_> = areas.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["statusline", "bar", "prompt", "chat"]);
    assert_eq!(areas[0].1.y, 0);
    assert_eq!(areas[1].1.y, 1);
    assert_eq!(areas[2].1.y, 2);
    assert_eq!((areas[3].1.y, areas[3].1.height), (3, 4));

    tui.resize(20, 3);
    tui.lua("bone.ui.layout = { 'chat', 'statusline' }");
    assert_eq!(tui.screen(), "\n\nSTATUS");
    assert!(tui.area("prompt").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn layout_nests_rows_and_columns() {
    let gate = Gate::new();
    let bone = blank_with(
        r#"
        bone.ui.views.user = function(item) return { { { "> " .. item.text, "Normal" } } } end
        bone.ui.statusline = function() return { "STATUS" } end
        bone.ui.regions.files = function(ctx) return { "files " .. ctx.width .. "x" .. ctx.height } end
        bone.ui.regions.notes = { size = 3, render = function(ctx) return { "N" .. ctx.width } end }
        bone.ui.layout = {
          "statusline",
          { cols = {
              { "files", size = "25%" },
              { rows = { "chat", "notes" } },
              { "message", size = 6 },
            }, sep = "|" },
          { "prompt", size = 1 },
        }
        "#,
    )
    .reply(Reply::text("ok").held_by(&gate))
    .start()
    .await;
    let mut tui = bone.tui_sized(41, 8).await;
    tui.send("go");
    tui.wait_requests(&bone, 1).await;
    tui.lua(r#"bone.notify("hi")"#);
    let screen = tui.wait_text("hi").await;
    let rows: Vec<&str> = screen.split('\n').collect();
    assert_eq!(rows[0], "STATUS", "{screen}");
    assert_eq!(rows[1], "files 10x6|> go                   |hi", "{screen}");
    assert!(rows[4].starts_with("          |N23"), "{screen}");

    tui.resize(40, 4);
    tui.lua(r#"bone.ui.layout = { { cols = { "chat", { "files", size = "fill" } } } }"#);
    let screen = tui.screen();
    assert!(
        screen.starts_with("> go                files 20x3"),
        "{screen}"
    );
    assert!(screen.ends_with("hi"), "{screen}");

    tui.resize(40, 12);
    tui.lua(r#"bone.ui.layout = { { "chat", size = "lots" } }"#);
    let screen = tui.screen();
    assert!(screen.contains("> go"), "{screen}");
    let log = tui.eval("table.concat(bone.api.log(30), '\\n')");
    assert!(log.contains("bad size \"lots\""), "{log}");
    gate.open();
}

#[tokio::test(flavor = "multi_thread")]
async fn left_and_right_are_columns_of_the_default_layout() {
    let gate = Gate::new();
    let bone = blank_with(
        r#"
        bone.ui.views.user = function(item) return { { { "> " .. item.text, "Normal" } } } end
        bone.ui.regions.left = { size = 6, render = function() return { "LEFT" } end }
        "#,
    )
    .reply(Reply::text("ok").held_by(&gate))
    .start()
    .await;
    let mut tui = bone.tui_sized(30, 4).await;
    tui.send("go");
    tui.wait_requests(&bone, 1).await;
    let screen = tui.wait_text("> go").await;
    assert!(screen.starts_with("LEFT  │> go\n"), "{screen}");
    gate.open();
}

#[tokio::test(flavor = "multi_thread")]
async fn panels_dock_beside_and_above_the_chat() {
    let bone = blank().start().await;
    let mut tui = bone.tui_sized(60, 10).await;
    tui.lua(
        r#"
        local rows = {}
        for i = 1, 20 do rows[i] = "row " .. i end
        p = bone.ui.panel.open({ id = "notes", size = 12, title = "Notes", lines = rows })
        t = bone.ui.panel.open({ dock = "top", render = function(ctx) return { "top " .. ctx.width } end })
        "#,
    );
    let screen = tui.screen();
    let rows: Vec<&str> = screen.lines().collect();
    assert_eq!(rows[0], format!("{:<47}│Notes", "top 47"), "{screen}");
    assert_eq!(rows[1], format!("{:<47}│row 1", ""), "{screen}");
    assert_eq!(rows[7], format!("{:<47}│row 7", ""), "{screen}");
    let notes = tui.area("panel:notes").unwrap();
    assert_eq!(
        (notes.x, notes.y, notes.width, notes.height),
        (48, 0, 12, 8)
    );
    assert_eq!(tui.eval("p:info().width"), "12");
    assert_eq!(tui.eval("p:info().rows"), "20");

    tui.lua("p:scroll(5); p:hide()");
    let screen = tui.screen();
    assert!(
        !screen.contains("Notes") && screen.starts_with("top 60"),
        "{screen}"
    );
    assert!(tui.area("panel:notes").is_none());
    assert_eq!(tui.eval("p:info().visible"), "false");
    tui.lua("p:toggle()");
    assert!(tui.screen().lines().nth(1).unwrap().ends_with("│row 6"));

    tui.lua("p:update({ min = 10 })");
    tui.resize(30, 10);
    assert!(!tui.screen().contains("Notes"));
    assert_eq!(tui.eval("p:info().visible"), "false");
    tui.lua("p:update({ min = 1, size = 0.5, dock = 'left', title = false })");
    tui.resize(60, 10);
    let screen = tui.screen();
    assert!(
        screen.lines().next().unwrap().starts_with("row 6"),
        "{screen}"
    );
    assert_eq!(tui.eval("p:info().width"), "30");
    let notes = tui.area("panel:notes").unwrap();
    assert_eq!((notes.x, notes.width), (0, 30));
    assert_eq!(
        tui.eval("#bone.ui.panel.list() .. bone.ui.panel.list()[1].id"),
        "2notes"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn panels_take_the_keyboard_and_scroll() {
    let bone = blank().start().await;
    let mut tui = bone.tui_sized(60, 10).await;
    tui.lua(
        r#"
        events, hits = {}, {}
        bone.on("panel/opened", function(ev) events[#events + 1] = "open:" .. ev.id .. ":" .. ev.kind end)
        bone.on("panel/closed", function(ev) events[#events + 1] = "close:" .. ev.id end)
        bone.on("focus/changed", function(ev) events[#events + 1] = "focus:" .. tostring(ev.panel) .. ":" .. ev.context end)
        local rows = {}
        for i = 1, 20 do rows[i] = "row " .. i end
        p = bone.ui.panel.open({
          id = "notes", size = 12, lines = rows,
          keys = { x = function(panel) hits[#hits + 1] = "x:" .. panel.id end },
          on_key = function(key, panel)
            if key == "y" then hits[#hits + 1] = "y:" .. panel.id; return true end
          end,
          on_close = function(panel) hits[#hits + 1] = "closed:" .. panel.id end,
        })
        other = bone.ui.panel.open({ id = "other", dock = "left", size = 10, lines = { "o" } })
        "#,
    );
    tui.screen();
    tui.lua("p:focus()");
    assert_eq!(tui.context(), "panel");
    assert_eq!(tui.eval("bone.ui.panel.focused()"), "notes");
    tui.type_text("xyz");
    assert_eq!(tui.eval("table.concat(hits, ',')"), "x:notes,y:notes");
    assert_eq!(tui.prompt_text(), "");
    tui.press("pagedown");
    assert_eq!(tui.eval("p:info().top"), "7");
    tui.press("end");
    assert!(tui.screen().lines().next().unwrap().ends_with("│row 13"));
    tui.press("home down");
    assert_eq!(tui.eval("p:info().top"), "1");
    tui.wheel((55, 2), false);
    assert_eq!(tui.eval("p:info().top"), "4");
    tui.wheel((55, 2), true);
    assert_eq!(tui.eval("p:info().top"), "1");
    tui.wheel((55, 2), false);
    assert_eq!(tui.eval("p:info().top"), "4");

    tui.press("tab");
    assert_eq!(tui.eval("bone.ui.panel.focused()"), "nil");
    tui.wheel((30, 2), false);
    tui.wheel((30, 2), true);
    assert_eq!(tui.eval("p:info().top"), "4");
    tui.wheel((55, 2), false);
    assert_eq!(tui.eval("p:info().top"), "7");
    tui.wheel((55, 2), true);
    assert_eq!(tui.eval("p:info().top"), "4");
    tui.type_text("a");
    assert_eq!(tui.prompt_text(), "a");
    tui.lua("bone.action('focus_next')");
    assert_eq!(tui.eval("bone.ui.panel.focused()"), "other");
    tui.press("escape");
    assert_eq!(tui.context(), "main");

    tui.lua(
        r#"
        bone.keymap.context("review", { fallback = "panel" })
        bone.keymap.set("r", function() hits[#hits + 1] = "review" end, { context = "review" })
        p:update({ context = "review" })
        "#,
    );
    tui.click("panel:notes");
    assert_eq!(tui.eval("bone.keymap.current()"), "review");
    assert_eq!(tui.eval("bone.ui.panel.focused()"), "notes");
    tui.press("r q down");
    assert_eq!(tui.eval("hits[#hits]"), "review");
    assert_eq!(tui.prompt_text(), "a");
    assert_eq!(tui.eval("p:info().top"), "5");

    tui.lua("p:hide()");
    assert_eq!(tui.context(), "main");
    tui.lua("p:show(); p:focus(); p:close()");
    assert_eq!(tui.context(), "main");
    assert_eq!(tui.eval("bone.ui.panel.get('notes') == nil"), "true");
    assert_eq!(tui.eval("hits[#hits]"), "closed:notes");
    assert_eq!(
        tui.eval("table.concat(events, ',')"),
        "open:notes:panel,open:other:panel,focus:notes:panel,focus:nil:main,\
         focus:other:panel,focus:nil:main,focus:notes:review,focus:nil:main,\
         focus:notes:review,focus:nil:main,close:notes"
    );
    assert_eq!(tui.eval("p:close()"), "false");
    assert_eq!(tui.eval("p:update({})"), "false");
}

#[tokio::test(flavor = "multi_thread")]
async fn panel_errors_and_following_content() {
    let bone = blank().start().await;
    let mut tui = bone.tui_sized(40, 12).await;
    for (code, want) in [
        ("bone.ui.panel.open({})", "needs render"),
        (
            "bone.ui.panel.open({ lines = {}, dock = 'middle' })",
            "unknown dock",
        ),
        (
            "bone.ui.panel.open({ lines = {}, size = -2 })",
            "panel size",
        ),
        (
            "bone.ui.panel.open({ lines = {}, id = 'a b' })",
            "invalid panel id",
        ),
        (
            "bone.ui.panel.open({ lines = {}, context = 'popup' })",
            "context cannot be popup",
        ),
        ("bone.ui.panel.focus('nope')", "no panel nope"),
    ] {
        let err = tui.eval(&format!("select(2, pcall(function() return {code} end))"));
        assert!(err.contains(want), "{code}: {err}");
    }
    tui.lua("bone.ui.panel.open({ id = 'a', lines = {}, focusable = false })");
    let err = tui.eval("select(2, pcall(bone.ui.panel.open, { id = 'a', lines = {} }))");
    assert!(err.contains("already open"), "{err}");
    let err = tui.eval("select(2, pcall(bone.ui.panel.focus, 'a'))");
    assert!(err.contains("not focusable"), "{err}");
    assert_eq!(tui.eval("#bone.ui.panel.list()"), "1");

    tui.lua(
        "b = bone.ui.panel.open({ id = 'b', dock = 'bottom', size = 2, render = function() error('boom') end })",
    );
    tui.screen();
    let log = tui.eval("table.concat(bone.api.log(30), '\\n')");
    assert!(log.contains("bone.ui.panel.b failed"), "{log}");
    tui.lua("b:set_lines({ 'fixed' })");
    assert!(tui.screen().contains("fixed"));

    tui.lua(
        r#"
        bone.ui.panel.close('a')
        log = {}
        f = bone.ui.panel.open({ id = 'log', dock = 'top', size = 3, follow = true, lines = log })
        for i = 1, 5 do log[i] = "entry " .. i end
        "#,
    );
    let screen = tui.screen();
    assert!(screen.starts_with("entry 3\nentry 4\nentry 5"), "{screen}");
    tui.lua("f:scroll(-1); log[6] = 'entry 6'");
    assert!(tui.screen().starts_with("entry 2"));
    tui.lua("f:scroll('bottom'); log[7] = 'entry 7'");
    assert!(tui.screen().starts_with("entry 5\nentry 6\nentry 7"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panel_tree_composes_and_publishes_its_geometry() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(80, 24).await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"
        p = bone.ui.panel.open({ id = 'tree', full_height = true, dock = 'left', title = 'TREE',
          render = function(ctx) panel_w = ctx.width; panel_h = ctx.height; return {'one', 'two'} end })
        bone.ui.layout = { { cols = { { panel = 'tree', size = 12 },
          { rows = { 'chat', 'prompt', 'statusline' } } }, sep = '│' } }
        bone.on('mouse', function(ev) mouse_region = ev.region; mouse_panel = ev.panel; return true end)
        "#,
    );
    let screen = tui.screen();
    assert!(
        screen.lines().next().unwrap().starts_with("TREE"),
        "{screen}"
    );
    let tree = tui.area("panel:tree").unwrap();
    assert_eq!((tree.x, tree.y, tree.width, tree.height), (0, 0, 12, 24));
    assert_eq!(tui.eval("panel_w .. ',' .. panel_h"), "12,23");
    assert_eq!(tui.area("chat").unwrap().x, 13);
    assert_eq!(tui.area("prompt").unwrap().x, 13);
    assert_eq!(tui.area("statusline").unwrap().x, 13);
    tui.click("panel:tree");
    assert_eq!(
        tui.eval("mouse_region .. ',' .. mouse_panel"),
        "panel:tree,tree"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_layout_clamps_tiny_and_oversubscribed_frames() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(80, 24).await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"
      bone.ui.panel.open({id='tiny', lines={'a'}})
      bone.ui.layout = {{ cols = { { panel='tiny', size=999999999 },
        { rows = { {'chat', size=65535}, {'prompt', size=65535} } },
        {'extra', size=65535} }, sep='│' }}
    "#,
    );
    for (width, height) in [(0, 0), (1, 1), (2, 2), (10, 3), (80, 24)] {
        tui.resize(width, height);
        let areas = tui.areas();
        within(&areas, width, height);
        if width == 80 {
            assert!(areas.iter().any(|(n, _)| n == "panel:tiny"), "{areas:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_auto_panel_reserves_the_prompt_and_a_row_of_chat() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(80, 24).await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"
        local lines = {}; for i=1,30 do lines[i]='PANEL' end
        bone.ui.panel.open({id='p', max=100, lines=lines})
        bone.ui.layout={'chat', {panel='p', size='auto'}, 'prompt'}
        "#,
    );
    let chat = tui.area("chat").unwrap();
    let prompt = tui.area("prompt").unwrap();
    let panel = tui.area("panel:p").unwrap();
    assert_eq!(chat.height, 3, "{chat:?} {panel:?} {prompt:?}");
    assert_eq!(prompt.height, 3, "{chat:?} {panel:?} {prompt:?}");
    assert_eq!(panel.height, 18, "{chat:?} {panel:?} {prompt:?}");
}
