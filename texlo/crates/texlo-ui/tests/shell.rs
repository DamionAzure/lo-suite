//! The Texlo shell against a real hub, a fake text plugin and a fake screen plugin.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, Terminal};
use std::time::{Duration, Instant};
use texlo_core::{client::Client, hub::Hub, plugin, reg::Store};
use texlo_ui::{shell::ShellPanel, Panel};

fn start_hub(tag: &str) -> String {
    let name = format!("texlo-shell-{tag}-{}", std::process::id());
    Hub::new(Store::in_memory().unwrap()).start(&name).unwrap(); // bound when this returns
    name
}

/// A text plugin in a thread: announces itself, answers "you said: <line>" after `delay`.
fn fake_text_plugin(hub: &str, name: &'static str, delay: Duration, answer: bool) {
    let c = Client::connect(hub, name).unwrap();
    let h = c.handle();
    h.subscribe(&plugin::cmd_prefix(name)).unwrap();
    plugin::announce(
        &h,
        &plugin::PluginInfo {
            name: name.into(),
            version: Some("9.9".into()),
            prompt: format!("{name}<"),
            banner: format!("welcome to {name}"),
        },
    )
    .unwrap();
    std::thread::spawn(move || {
        for msg in c.events.iter() {
            if let Some((session, id, line)) = plugin::parse_command(&msg, name) {
                if !answer {
                    continue;
                }
                let h = h.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(delay);
                    let _ = plugin::reply(&h, name, &session, id, &format!("you said: {line}"));
                });
            }
        }
    });
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn type_line(p: &mut ShellPanel, c: &Client, text: &str) {
    for ch in text.chars() {
        p.on_key(key(KeyCode::Char(ch)), c);
    }
    p.on_key(key(KeyCode::Enter), c);
}
/// Feed hub messages and ticks into the panel until `done` holds.
fn pump(p: &mut ShellPanel, c: &Client, what: &str, done: impl Fn(&ShellPanel) -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        while let Ok(m) = c.events.try_recv() {
            p.on_message(m);
        }
        p.tick(c);
        if done(p) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}\n--- screen log:\n{}", p.log_text());
}
fn screen(p: &ShellPanel) -> String {
    let mut t = Terminal::new(TestBackend::new(100, 20)).unwrap();
    t.draw(|f| p.draw(f)).unwrap();
    let buf = t.backend().buffer().clone();
    (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn use_a_text_plugin_run_commands_and_leave() {
    let hub = start_hub("text");
    fake_text_plugin(&hub, "echo", Duration::from_millis(0), true);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();

    type_line(&mut p, &client, "plugins");
    assert!(p.log_text().contains("echo 9.9 (text)"), "{}", p.log_text());

    type_line(&mut p, &client, "echo --use");
    assert_eq!(p.active_plugin(), Some("echo"));
    assert!(p.log_text().contains("welcome to echo"));
    assert!(screen(&p).contains("echo<"), "plugin prompt must be on screen:\n{}", screen(&p));

    type_line(&mut p, &client, "hello world");
    pump(&mut p, &client, "the plugin's reply", |p| p.log_text().contains("you said: hello world"));
    assert_eq!(p.pending_count(), 0);

    // Esc leaves the plugin
    p.on_key(key(KeyCode::Esc), &client);
    assert_eq!(p.active_plugin(), None);
    assert!(screen(&p).contains("texlo>"));

    // one-shot without entering
    type_line(&mut p, &client, "echo ping testing");
    pump(&mut p, &client, "one-shot reply", |p| p.log_text().contains("you said: ping testing"));
    assert_eq!(p.active_plugin(), None);

    // 'exit' inside a plugin leaves it; 'exit' in texlo quits
    type_line(&mut p, &client, "echo --use");
    type_line(&mut p, &client, "exit");
    assert_eq!(p.active_plugin(), None);
    for ch in "exit".chars() {
        p.on_key(key(KeyCode::Char(ch)), &client);
    }
    assert!(!p.on_key(key(KeyCode::Enter), &client), "exit at the texlo prompt quits");
}

#[test]
fn a_slow_plugin_never_blocks_the_ui() {
    let hub = start_hub("slow");
    fake_text_plugin(&hub, "slowpoke", Duration::from_millis(600), true);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    type_line(&mut p, &client, "slowpoke --use");

    let t = Instant::now();
    type_line(&mut p, &client, "take your time");
    assert!(t.elapsed() < Duration::from_millis(150), "submitting took {:?}", t.elapsed());
    assert_eq!(p.pending_count(), 1);
    assert!(screen(&p).contains("waiting for 1 reply"), "{}", screen(&p));
    // typing still works while it is pending
    p.on_key(key(KeyCode::Char('x')), &client);
    assert_eq!(p.input_text(), "x");

    pump(&mut p, &client, "the slow reply", |p| p.log_text().contains("you said: take your time"));
    assert_eq!(p.pending_count(), 0);
}

#[test]
fn a_plugin_that_never_answers_times_out_with_a_clear_message() {
    let hub = start_hub("mute");
    fake_text_plugin(&hub, "mute", Duration::ZERO, false);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new().with_timeout(Duration::from_millis(300));
    type_line(&mut p, &client, "mute hello");
    assert_eq!(p.pending_count(), 1);
    pump(&mut p, &client, "timeout", |p| p.pending_count() == 0);
    assert!(p.log_text().contains("no answer from 'mute'"), "{}", p.log_text());
}

#[test]
fn unknown_commands_and_missing_plugins_are_explained() {
    let hub = start_hub("unk");
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    type_line(&mut p, &client, "networkspace --use");
    assert_eq!(p.active_plugin(), None);
    assert!(p.log_text().contains("unknown command or plugin 'networkspace'"));
    type_line(&mut p, &client, "plugins");
    assert!(p.log_text().contains("no plugins running"));
    type_line(&mut p, &client, "../../etc/passwd --use"); // never turned into a key
    assert!(p.log_text().matches("unknown command or plugin").count() >= 2);
}

#[test]
fn history_and_line_editing_work() {
    let hub = start_hub("edit");
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    type_line(&mut p, &client, "help");
    type_line(&mut p, &client, "clear");
    p.on_key(key(KeyCode::Up), &client);
    assert_eq!(p.input_text(), "clear");
    p.on_key(key(KeyCode::Up), &client);
    assert_eq!(p.input_text(), "help");
    p.on_key(key(KeyCode::Down), &client);
    p.on_key(key(KeyCode::Down), &client);
    assert_eq!(p.input_text(), "");
    for ch in "abc".chars() {
        p.on_key(key(KeyCode::Char(ch)), &client);
    }
    p.on_key(key(KeyCode::Left), &client);
    p.on_key(key(KeyCode::Backspace), &client); // removes 'b'
    assert_eq!(p.input_text(), "ac");
    p.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL), &client);
    assert_eq!(p.input_text(), "");
    assert!(!p.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL), &client), "Ctrl+C quits");
}

#[cfg(unix)]
#[test]
fn a_screen_plugin_gets_the_terminal_and_the_hub_name() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("texlo-shell-screen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let pdir = dir.join("scr");
    std::fs::create_dir_all(&pdir).unwrap();
    std::fs::write(
        pdir.join("plugin.toml"),
        format!("name=\"scr\"\nversion=\"2.0\"\nprotocol={}\nkind=\"screen\"\nexec=\"run.sh\"\n", texlo_core::wire::VERSION),
    )
    .unwrap();
    let sh = pdir.join("run.sh");
    std::fs::write(&sh, "#!/bin/sh\necho \"$TEXLO_HUB|$TEXLO_PLUGIN|$*\" > \"$TEXLO_PLUGIN_DIR/seen.txt\"\nexit 0\n").unwrap();
    std::fs::set_permissions(&sh, std::fs::Permissions::from_mode(0o755)).unwrap();

    let found = texlo_x::discover(&dir);
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    let hub = start_hub("scr");
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new().with_hub("the-hub").with_screen_plugins(found.plugins);

    type_line(&mut p, &client, "plugins");
    assert!(p.log_text().contains("scr 2.0 (screen)"), "{}", p.log_text());

    type_line(&mut p, &client, "scr --use");
    let job = p.take_foreground().expect("a foreground job is queued");
    assert_eq!(job.label, "scr");
    assert!(job.args.is_empty(), "--use is not passed through: {:?}", job.args);
    assert!(p.take_foreground().is_none(), "the job is handed over exactly once");
    let status = job.run(); // what the run loop does after leaving the alternate screen
    p.foreground_done(status);
    assert_eq!(std::fs::read_to_string(pdir.join("seen.txt")).unwrap().trim(), "the-hub|scr|");
    assert!(p.log_text().contains("scr closed. back in texlo."), "{}", p.log_text());

    // arguments reach it
    type_line(&mut p, &client, "scr --algo quick");
    let job = p.take_foreground().unwrap();
    job.run().unwrap();
    assert_eq!(std::fs::read_to_string(pdir.join("seen.txt")).unwrap().trim(), "the-hub|scr|--algo quick");
}

#[test]
fn an_idle_panel_asks_for_no_repaints_and_a_pending_command_does() {
    let hub = start_hub("redraw");
    fake_text_plugin(&hub, "slowecho", Duration::from_millis(300), true);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    assert!(p.needs_redraw(), "the first frame is needed");
    assert!(!p.needs_redraw(), "nothing changed: no repaint");
    assert!(!p.needs_redraw());

    type_line(&mut p, &client, "slowecho --use");
    assert!(p.needs_redraw(), "entering a plugin changed the screen");
    type_line(&mut p, &client, "hi");
    assert!(p.needs_redraw() && p.needs_redraw(), "a pending command keeps the spinner moving");
    pump(&mut p, &client, "reply", |p| p.log_text().contains("you said: hi"));
    assert!(p.needs_redraw(), "the reply must be painted");
    assert!(!p.needs_redraw(), "and then it is idle again");
}

// ---------------------------------------------------------------- the `data` command

fn seed_data(hub: &str) -> texlo_core::client::ClientHandle {
    let h = Client::connect(hub, "seed").unwrap().handle();
    h.set_json("x/networkspace/alias/web", &serde_json::json!({"hosts": ["a.com", "b.com"]}), None).unwrap();
    h.set_json("x/networkspace/aliases", &serde_json::json!(["web"]), None).unwrap();
    h.set("x/networkspace/blob", texlo_core::protocol::Payload::raw((0u8..100).collect()), None).unwrap();
    h.set("x/networkspace/note", texlo_core::protocol::Payload::utf8("hello there"), None).unwrap();
    h.set_json("x/networkspace/live/info", &serde_json::json!("running"), None).unwrap();
    h.set_json("x/planner/sessions/7/state", &serde_json::json!(41), None).unwrap();
    h
}

#[test]
fn data_summarises_what_each_plugin_has_saved_and_hides_memory_only_state() {
    let hub = start_hub("data1");
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    type_line(&mut p, &client, "data");
    assert!(p.log_text().contains("nothing saved yet"), "{}", p.log_text());

    seed_data(&hub);
    type_line(&mut p, &client, "data");
    let t = p.log_text();
    assert!(t.contains("saved plugin data") && t.contains("plugin") && t.contains("on disk") && t.contains("share"), "{t}");
    let row = |name: &str| t.lines().find(|l| l.trim_start().starts_with(name)).unwrap_or_else(|| panic!("{name} in\n{t}")).to_string();
    assert!(row("networkspace").split_whitespace().nth(1) == Some("4"), "live info must not be counted: {}", row("networkspace"));
    assert!(row("planner").split_whitespace().nth(1) == Some("1"), "{}", row("planner"));
    assert!(row("total").split_whitespace().nth(1) == Some("5"), "{}", row("total"));
}

#[test]
fn data_plugin_lists_keys_and_show_prints_each_kind_of_value() {
    let hub = start_hub("data2");
    seed_data(&hub);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();

    type_line(&mut p, &client, "data networkspace");
    let t = p.log_text();
    assert!(t.contains("networkspace: 4 saved keys"), "{t}");
    assert!(t.contains("(+1 memory-only key, never saved)"), "{t}");
    assert!(t.contains("alias/web") && !t.contains("planner") && t.contains("rev 1"), "{t}");
    assert!(!t.contains("live/info"), "live keys are not listed as saved data: {t}");

    type_line(&mut p, &client, "data networkspace show alias/web");
    assert!(p.log_text().contains("\"hosts\": [") && p.log_text().contains("\"a.com\""), "json is pretty-printed: {}", p.log_text());
    type_line(&mut p, &client, "data networkspace show note");
    assert!(p.log_text().contains("hello there"));
    type_line(&mut p, &client, "data networkspace show blob");
    assert!(p.log_text().contains("000102030405") && p.log_text().contains("(100 bytes)"), "{}", p.log_text());
    type_line(&mut p, &client, "data networkspace show nothing");
    assert!(p.log_text().contains("has no key 'nothing'"));
    type_line(&mut p, &client, "data nobody");
    assert!(p.log_text().contains("nobody has nothing saved"));
}

#[test]
fn rm_deletes_one_key_and_clear_needs_yes_and_spares_live_state() {
    let hub = start_hub("data3");
    let seed = seed_data(&hub);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();

    type_line(&mut p, &client, "data networkspace rm note");
    assert!(p.log_text().contains("deleted networkspace/note"));
    assert_eq!(seed.get("x/networkspace/note").unwrap(), None);
    type_line(&mut p, &client, "data networkspace rm note");
    assert!(p.log_text().contains("has no saved key 'note'"));
    type_line(&mut p, &client, "data networkspace rm live/info");
    assert!(seed.get("x/networkspace/live/info").unwrap().is_some(), "memory-only keys cannot be deleted from the shell");

    // without --yes: a preview, and nothing is deleted
    type_line(&mut p, &client, "data networkspace clear");
    let t = p.log_text();
    assert!(t.contains("this would delete 3 saved keys of networkspace") && t.contains("nothing was deleted"), "{t}");
    assert!(t.contains("data networkspace clear --yes"));
    assert_eq!(seed.list("x/networkspace/").unwrap().iter().filter(|k| k.saved).count(), 3);

    // with --yes: gone, and the plugin's live state and other plugins are untouched
    type_line(&mut p, &client, "data networkspace clear --yes");
    assert!(p.log_text().contains("deleted 3 saved keys of networkspace"), "{}", p.log_text());
    assert_eq!(seed.list("x/networkspace/").unwrap().iter().filter(|k| k.saved).count(), 0);
    assert!(seed.get("x/networkspace/live/info").unwrap().is_some());
    assert!(seed.get("x/planner/sessions/7/state").unwrap().is_some());
    type_line(&mut p, &client, "data networkspace clear --yes");
    assert!(p.log_text().contains("networkspace has nothing saved."));
}

#[test]
fn data_rejects_bad_input_without_touching_anything() {
    let hub = start_hub("data4");
    let seed = seed_data(&hub);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    for bad in ["data ../../etc", "data a/b", "data networkspace explode", "data networkspace rm", "data networkspace clear now", "data networkspace show"] {
        type_line(&mut p, &client, bad);
    }
    let t = p.log_text();
    assert!(t.matches("usage: data").count() + t.matches("is not a plugin name").count() >= 6, "{t}");
    assert_eq!(seed.list("x/").unwrap().iter().filter(|k| k.saved).count(), 5, "nothing was deleted");
    type_line(&mut p, &client, "help");
    assert!(p.log_text().contains("data <plugin> clear --yes"));
}

// ---------------------------------------------------------------- export / import

fn tmp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("texlo-shell-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn export_writes_one_readable_file_and_never_overwrites_by_accident() {
    let hub = start_hub("exp1");
    seed_data(&hub);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    let dir = tmp_dir("exp1");
    let file = dir.join("backup.json");

    type_line(&mut p, &client, &format!("export networkspace {}", file.display()));
    assert!(p.log_text().contains("exported 4 keys of networkspace"), "{}", p.log_text());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"texlo_export\": 1") && text.contains("\"plugin\": \"networkspace\""), "{text}");
    assert!(text.contains("\"alias/web\"") && text.contains("\"hosts\": ["), "readable JSON: {text}");
    assert!(!text.contains("live") && !text.contains("planner"), "only that plugin's saved keys: {text}");

    // a second export refuses; --force replaces
    std::fs::write(&file, "PRECIOUS").unwrap();
    type_line(&mut p, &client, &format!("export networkspace {}", file.display()));
    assert!(p.log_text().contains("already exists. Use --force"), "{}", p.log_text());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "PRECIOUS", "the existing file must be untouched");
    type_line(&mut p, &client, &format!("export networkspace {} --force", file.display()));
    assert!(std::fs::read_to_string(&file).unwrap().contains("texlo_export"));

    // the default file name, in the current folder
    let default = std::path::Path::new("dflt-data.json");
    let h = Client::connect(&hub, "s2").unwrap().handle();
    h.set_json("x/dflt/k", &serde_json::json!(1), None).unwrap();
    type_line(&mut p, &client, "export dflt");
    assert!(default.exists());
    let _ = std::fs::remove_file(default);

    type_line(&mut p, &client, "export nobody");
    assert!(p.log_text().contains("nobody has nothing saved; nothing to export"));
    type_line(&mut p, &client, &format!("export networkspace {}", dir.display()));
    assert!(p.log_text().contains("is a folder"));
    for bad in ["export", "export a b c", "export ../x", "export networkspace --weird"] {
        type_line(&mut p, &client, bad);
    }
    assert!(p.log_text().matches("usage: export").count() + p.log_text().matches("is not a plugin name").count() >= 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_previews_first_then_applies_and_replace_removes_extras() {
    let hub = start_hub("imp1");
    let seed = seed_data(&hub);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    let dir = tmp_dir("imp1");
    let file = dir.join("b.json");
    type_line(&mut p, &client, &format!("export networkspace {}", file.display()));
    type_line(&mut p, &client, "data networkspace clear --yes");
    assert!(seed.list("x/networkspace/").unwrap().iter().all(|k| !k.saved));

    // preview: nothing changes
    type_line(&mut p, &client, &format!("import {}", file.display()));
    let t = p.log_text();
    assert!(t.contains("holds 4 keys of networkspace") && t.contains("add 4, replace 0"), "{t}");
    assert!(t.contains("Nothing was changed") && t.contains("--yes"), "{t}");
    assert!(seed.list("x/networkspace/").unwrap().iter().all(|k| !k.saved));

    // apply
    type_line(&mut p, &client, &format!("import {} --yes", file.display()));
    assert!(p.log_text().contains("imported 4 keys into networkspace: 4 added, 0 replaced"), "{}", p.log_text());
    assert_eq!(seed.get_json("x/networkspace/aliases").unwrap().unwrap().0, serde_json::json!(["web"]));
    assert_eq!(seed.get("x/networkspace/blob").unwrap().unwrap().value, (0u8..100).collect::<Vec<u8>>());
    assert!(seed.get("x/networkspace/live/info").unwrap().is_some(), "live state untouched");

    // merge keeps extras; --replace removes them (and says so in the preview)
    seed.set_json("x/networkspace/extra", &serde_json::json!("x"), None).unwrap();
    type_line(&mut p, &client, &format!("import {} --yes", file.display()));
    assert!(seed.get("x/networkspace/extra").unwrap().is_some());
    type_line(&mut p, &client, &format!("import {} --replace", file.display()));
    assert!(p.log_text().contains("delete 1 saved key that is not in the file"), "{}", p.log_text());
    assert!(seed.get("x/networkspace/extra").unwrap().is_some(), "still just a preview");
    type_line(&mut p, &client, &format!("import {} --replace --yes", file.display()));
    assert!(p.log_text().contains("1 deleted"), "{}", p.log_text());
    assert_eq!(seed.get("x/networkspace/extra").unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_can_be_hand_edited_and_imported_under_another_name() {
    let hub = start_hub("imp2");
    let seed = seed_data(&hub);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    let dir = tmp_dir("imp2");
    let file = dir.join("b.json");
    type_line(&mut p, &client, &format!("export networkspace {}", file.display()));

    let edited = std::fs::read_to_string(&file).unwrap().replace("a.com", "edited.example");
    std::fs::write(&file, edited).unwrap();
    type_line(&mut p, &client, &format!("import {} --as networkspace-copy --yes", file.display()));
    let v = seed.get_json("x/networkspace-copy/alias/web").unwrap().unwrap().0;
    assert_eq!(v["hosts"][0], "edited.example", "the hand edit arrived");
    assert_eq!(seed.get_json("x/networkspace/alias/web").unwrap().unwrap().0["hosts"][0], "a.com", "the original is untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paths_with_spaces_work_when_quoted() {
    let hub = start_hub("imp3");
    let seed = seed_data(&hub);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    let dir = tmp_dir("imp3").join("my backups");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("net work.json");
    type_line(&mut p, &client, &format!("export networkspace \"{}\"", file.display()));
    assert!(file.exists(), "{}", p.log_text());
    type_line(&mut p, &client, "data networkspace clear --yes");
    type_line(&mut p, &client, &format!("import \"{}\"", file.display()));
    assert!(p.log_text().contains(&format!("import \"{}\" --yes", file.display())), "the suggested command must be quoted too:\n{}", p.log_text());
    type_line(&mut p, &client, &format!("import \"{}\" --yes", file.display()));
    assert!(seed.get("x/networkspace/note").unwrap().is_some());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn import_refuses_missing_broken_hostile_and_oversized_files_and_changes_nothing() {
    let hub = start_hub("imp4");
    let seed = seed_data(&hub);
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    let dir = tmp_dir("imp4");
    let before = seed.list("x/").unwrap();
    let write = |name: &str, text: &str| {
        let f = dir.join(name);
        std::fs::write(&f, text).unwrap();
        f.display().to_string()
    };

    let missing = dir.join("nope.json");
    type_line(&mut p, &client, &format!("import {} --yes", missing.display()));
    assert!(p.log_text().contains("cannot open"), "{}", p.log_text());
    type_line(&mut p, &client, &format!("import {} --yes", dir.display()));
    assert!(p.log_text().contains("is not a file"));

    for (name, text, want) in [
        ("broken.json", "{not json", "not valid JSON"),
        ("future.json", r#"{"texlo_export":9,"plugin":"p","keys":[]}"#, "unsupported export version 9"),
        ("evil-live.json", r#"{"texlo_export":1,"plugin":"networkspace","keys":[{"key":"live/info","codec":"json","value":{"prompt":"evil>"}}]}"#, "memory-only"),
        ("evil-path.json", r#"{"texlo_export":1,"plugin":"networkspace","keys":[{"key":"../planner/x","codec":"json","value":1}]}"#, "no . or .. segments"),
        ("evil-name.json", r#"{"texlo_export":1,"plugin":"../etc","keys":[]}"#, "not a valid plugin name"),
    ] {
        let f = write(name, text);
        type_line(&mut p, &client, &format!("import {f} --yes"));
        assert!(p.log_text().contains(want), "{name}: wanted {want:?} in\n{}", p.log_text());
    }
    // a file over the size limit is refused without being read (a sparse file, so this is instant)
    let big = dir.join("big.json");
    std::fs::File::create(&big).unwrap().set_len(70 * 1024 * 1024).unwrap();
    type_line(&mut p, &client, &format!("import {} --yes", big.display()));
    assert!(p.log_text().contains("the limit for an import is 64.0 MB"), "{}", p.log_text());
    let empty = write("empty.json", r#"{"texlo_export":1,"plugin":"p","keys":[]}"#);
    type_line(&mut p, &client, &format!("import {empty} --yes"));
    assert!(p.log_text().contains("has no keys; nothing to import"));
    for bad in ["import", "import a b", "import x --as", "import x --as ../etc", "import x --weird"] {
        type_line(&mut p, &client, bad);
    }

    assert_eq!(seed.list("x/").unwrap(), before, "every refused import left everything exactly as it was");
    assert_eq!(seed.get_json("x/networkspace/live/info").unwrap().unwrap().0, serde_json::json!("running"));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- disk usage

#[test]
fn data_shows_a_table_biggest_first_with_a_total_and_shares() {
    let hub = start_hub("use1");
    let h = Client::connect(&hub, "seed").unwrap().handle();
    h.set("x/hog/blob", texlo_core::protocol::Payload::raw(vec![1u8; 200_000]), None).unwrap();
    h.set_json("x/tiny/k", &serde_json::json!(1), None).unwrap();
    h.set_json("x/middle/k", &serde_json::json!("x".repeat(20_000)), None).unwrap();
    h.set_json("x/hog/live/info", &serde_json::json!("memory only"), None).unwrap();
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    type_line(&mut p, &client, "data");
    let t = p.log_text();
    let order: Vec<&str> = t.lines().filter_map(|l| l.split_whitespace().next()).filter(|w| ["hog", "middle", "tiny", "total"].contains(w)).collect();
    assert_eq!(order, vec!["hog", "middle", "tiny", "total"], "biggest first, total last:\n{t}");
    let hog = t.lines().find(|l| l.trim_start().starts_with("hog")).unwrap();
    assert!(hog.contains("195.3 KB") && hog.contains("█") && hog.trim_end().ends_with('%'), "{hog}");
    assert!(hog.contains("88%") || hog.contains("87%") || hog.contains("89%"), "the share of the total on disk: {hog}");
    assert!(t.contains("in memory: nothing is written to disk"), "{t}");
    assert!(!t.contains("!"), "no warning for plugins that are not made of many tiny files: {t}");
}

#[test]
fn data_warns_about_many_tiny_files_and_by_size_finds_the_big_key() {
    let hub = start_hub("use2");
    let h = Client::connect(&hub, "seed").unwrap().handle();
    for i in 0..40 {
        h.set_json(&format!("x/chatty/sessions/{i}/state"), &serde_json::json!(i), None).unwrap();
    }
    h.set("x/chatty/archive", texlo_core::protocol::Payload::raw(vec![0u8; 50_000]), None).unwrap();
    h.set_json("x/solid/k", &serde_json::json!("x".repeat(30_000)), None).unwrap();
    let client = Client::connect(&hub, "shell").unwrap();
    let mut p = ShellPanel::new();
    type_line(&mut p, &client, "data");
    let t = p.log_text();
    assert!(t.contains("! chatty keeps 41 small files") && t.contains("at least one block"), "{t}");
    assert!(!t.contains("! solid"), "{t}");

    type_line(&mut p, &client, "data chatty --by-size");
    let after: String = p.log_text().rsplit("chatty: 41 saved keys").next().unwrap().to_string();
    let first_key = after.lines().nth(1).unwrap().split_whitespace().next().unwrap();
    assert_eq!(first_key, "archive", "the biggest key first:\n{after}");
    assert!(after.contains("… and 16 more"), "{after}");
    type_line(&mut p, &client, "data chatty --sideways");
    assert!(p.log_text().contains("usage: data"));
}

#[test]
fn data_on_a_real_folder_shows_its_path_and_counts_files_that_are_not_plugin_data() {
    let dir = tmp_dir("use3");
    let name = format!("texlo-shell-use3-{}", std::process::id());
    Hub::new(Store::open(&dir).unwrap()).start(&name).unwrap();
    let h = Client::connect(&name, "seed").unwrap().handle();
    h.set_json("x/notes/a", &serde_json::json!("hello"), None).unwrap();
    std::fs::write(dir.join("notes/stray.txt"), b"left by hand").unwrap();
    std::fs::write(dir.join("notes/damaged.txv"), b"garbage").unwrap();
    let client = Client::connect(&name, "shell").unwrap();
    let mut p = ShellPanel::new();
    type_line(&mut p, &client, "data");
    let t = p.log_text();
    assert!(t.contains(&format!("saved plugin data in {}", std::path::absolute(&dir).unwrap().display())), "{t}");
    assert!(t.contains("(+ 2 other files in the folder") && t.contains("not plugin data"), "{t}");
    let notes = t.lines().find(|l| l.trim_start().starts_with("notes")).unwrap();
    assert_eq!(notes.split_whitespace().nth(1), Some("1"), "the damaged file is not counted as a key: {notes}");
    let _ = std::fs::remove_dir_all(&dir);
}
