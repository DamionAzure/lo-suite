use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use texlo_x::launcher::discover;
use texlo_x::{Launcher, LauncherConfig, State};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("texlo-launcher-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn manifest(dir: &Path, name: &str, extra: &str) {
    let p = dir.join(name);
    fs::create_dir_all(&p).unwrap();
    fs::write(
        p.join("plugin.toml"),
        format!("name = \"{name}\"\nprotocol = {}\nexec = \"run.sh\"\n{extra}", texlo_core::wire::VERSION),
    )
    .unwrap();
}

#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let f = dir.join(name).join("run.sh");
    fs::write(&f, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).unwrap();
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for: {what}");
}

fn state_of(l: &Launcher, name: &str) -> State {
    l.status().into_iter().find(|s| s.name == name).unwrap().state
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

#[cfg(unix)]
fn fast() -> LauncherConfig {
    LauncherConfig {
        initial_backoff: Duration::from_millis(20),
        max_backoff: Duration::from_millis(80),
        fast_window: Duration::from_secs(5),
        max_fast_crashes: 4,
    }
}

#[cfg(unix)]
#[test]
fn discovery_accepts_good_plugins_and_explains_bad_ones() {
    let d = tmp("discover");
    manifest(&d, "good", "");
    script(&d, "good", "sleep 30");

    // built for a different protocol
    manifest(&d, "future", "");
    fs::write(d.join("future/plugin.toml"), "name=\"future\"\nprotocol=99\nexec=\"run.sh\"\n").unwrap();
    script(&d, "future", "true");

    // tries to run something outside its own folder
    manifest(&d, "escape", "");
    fs::write(d.join("escape/plugin.toml"), format!("name=\"escape\"\nprotocol={}\nexec=\"../good/run.sh\"\n", texlo_core::wire::VERSION)).unwrap();

    // manifest but no binary
    manifest(&d, "nobin", "");

    // binary without the executable bit
    manifest(&d, "noexec", "");
    fs::write(d.join("noexec/run.sh"), "#!/bin/sh\n").unwrap();

    // hidden folders and plain folders are ignored
    manifest(&d, ".hidden", "");
    fs::create_dir_all(d.join("not-a-plugin")).unwrap();

    let found = discover(&d);
    let names: Vec<_> = found.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["good"]);

    let why = |dir: &str| found.errors.iter().find(|(p, _)| p.ends_with(dir)).map(|(_, e)| e.clone()).unwrap_or_default();
    assert!(why("future").contains("protocol 99") && why("future").contains("speaks"), "{}", why("future"));
    assert!(why("escape").contains("relative path"), "{}", why("escape"));
    assert!(why("nobin").contains("not found"), "{}", why("nobin"));
    assert!(why("noexec").contains("not executable"), "{}", why("noexec"));
    assert_eq!(found.errors.len(), 4, "{:?}", found.errors);
}

#[cfg(unix)]
#[test]
fn starts_with_env_logs_output_and_stops_cleanly() {
    let d = tmp("run");
    manifest(&d, "echoer", "");
    script(&d, "echoer", "echo \"hub=$TEXLO_HUB plugin=$TEXLO_PLUGIN\"\necho oops >&2\nexec sleep 30");

    let mut l = Launcher::with_config("hub-x", &d, fast());
    assert_eq!(state_of(&l, "echoer"), State::Stopped);
    for (name, r) in l.start_autostart() {
        r.unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    wait_until("running", || state_of(&l, "echoer") == State::Running);
    let pid = l.status()[0].pid.expect("pid while running");
    assert!(alive(pid));

    wait_until("log written", || fs::read_to_string(l.log_path("echoer")).map(|t| t.contains("plugin=echoer") && t.contains("oops")).unwrap_or(false));
    let log = fs::read_to_string(l.log_path("echoer")).unwrap();
    assert!(log.contains("hub=hub-x plugin=echoer"), "{log}");

    assert!(l.start("echoer").is_err(), "double start must be refused");
    l.stop("echoer").unwrap();
    assert_eq!(state_of(&l, "echoer"), State::Stopped);
    assert!(l.status()[0].pid.is_none());
    wait_until("process gone", || !alive(pid));

    // and it can be started again afterwards
    l.start("echoer").unwrap();
    wait_until("running again", || state_of(&l, "echoer") == State::Running);
    assert!(l.start("nope").is_err());
}

#[cfg(unix)]
#[test]
fn flaky_plugin_is_restarted_with_backoff() {
    let d = tmp("flaky");
    manifest(&d, "flaky", "");
    // fails on the first two boots, then stays up
    script(&d, "flaky", "f=\"$TEXLO_PLUGIN_DIR/count\"\nn=$(cat \"$f\" 2>/dev/null || echo 0)\nn=$((n+1))\necho $n > \"$f\"\necho \"boot $n\"\n[ $n -lt 3 ] && exit 1\nexec sleep 30");

    let mut l = Launcher::with_config("h", &d, fast());
    l.start("flaky").unwrap();
    wait_until("third boot is up", || {
        let s = &l.status()[0];
        s.state == State::Running && s.restarts == 2
    });
    assert_eq!(l.status()[0].last_exit.as_deref(), Some("exit code 1"));
    assert!(fs::read_to_string(l.log_path("flaky")).unwrap().contains("boot 3"));
}

#[cfg(unix)]
#[test]
fn crash_loop_is_detected_and_given_up_on() {
    let d = tmp("loop");
    manifest(&d, "doomed", "");
    script(&d, "doomed", "exit 7");

    let mut l = Launcher::with_config("h", &d, fast());
    l.start("doomed").unwrap();
    wait_until("failed", || matches!(state_of(&l, "doomed"), State::Failed(_)));
    match state_of(&l, "doomed") {
        State::Failed(why) => assert!(why.contains("crash loop") && why.contains("exit code 7"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(l.status()[0].restarts, 3); // 4 fast exits = 3 restarts, then give up
    // a manual start gives it a clean slate
    l.start("doomed").unwrap();
}

#[cfg(unix)]
#[test]
fn restart_policy_never_leaves_it_alone() {
    let d = tmp("never");
    manifest(&d, "oneshot", "restart = \"never\"\n");
    script(&d, "oneshot", "exit 3");
    let mut l = Launcher::with_config("h", &d, fast());
    l.start("oneshot").unwrap();
    wait_until("exited", || state_of(&l, "oneshot") == State::Exited);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(l.status()[0].restarts, 0);
    assert_eq!(l.status()[0].last_exit.as_deref(), Some("exit code 3"));
}

#[cfg(unix)]
#[test]
fn autostart_false_is_respected_and_drop_kills_children() {
    let d = tmp("drop");
    manifest(&d, "auto", "");
    script(&d, "auto", "exec sleep 30");
    manifest(&d, "manual", "autostart = false\n");
    script(&d, "manual", "exec sleep 30");

    let pid;
    {
        let mut l = Launcher::with_config("h", &d, fast());
        l.start_autostart();
        wait_until("auto running", || state_of(&l, "auto") == State::Running);
        assert_eq!(state_of(&l, "manual"), State::Stopped, "autostart=false must not start");
        pid = l.status().iter().find(|s| s.name == "auto").unwrap().pid.unwrap();
        assert!(alive(pid));
    } // launcher dropped here
    wait_until("child killed on drop", || !alive(pid));
}

#[cfg(unix)]
#[test]
fn screen_plugins_are_found_but_never_autostarted_or_supervised() {
    let d = tmp("screen");
    manifest(&d, "svc", "");
    script(&d, "svc", "exec sleep 30");
    manifest(&d, "screeny", "kind = \"screen\"\n");
    script(&d, "screeny", "exec sleep 30");

    let mut l = Launcher::with_config("h", &d, fast());
    assert_eq!(l.names(), vec!["screeny".to_string(), "svc".to_string()]);
    assert_eq!(l.screen_plugins().len(), 1);
    assert_eq!(l.screen_plugins()[0].name, "screeny");
    // only the service shows up as something that is kept running
    assert_eq!(l.status().len(), 1);
    assert_eq!(l.status()[0].name, "svc");

    l.start_autostart();
    wait_until("service running", || state_of(&l, "svc") == State::Running);
    let err = l.start("screeny").unwrap_err().to_string();
    assert!(err.contains("screen plugin") && err.contains("--use"), "{err}");
}

#[cfg(unix)]
#[test]
fn a_relative_plugins_folder_works_because_paths_are_made_absolute() {
    // `plugins.d` is relative by default; plugins start with their own folder as cwd.
    let rel = PathBuf::from(format!(".relplug-{}", std::process::id()));
    let _ = fs::remove_dir_all(&rel);
    fs::create_dir_all(&rel).unwrap();
    manifest(&rel, "rel", "");
    script(&rel, "rel", "echo up > \"$TEXLO_PLUGIN_DIR/ran.txt\"\nexec sleep 30");

    let mut l = Launcher::with_config("h", &rel, fast());
    assert!(l.errors().is_empty(), "{:?}", l.errors());
    assert!(l.screen_plugins().is_empty());
    l.start("rel").unwrap();
    wait_until("running", || state_of(&l, "rel") == State::Running);
    wait_until("it really ran", || rel.join("rel/ran.txt").exists());
    assert!(discover(&rel).plugins[0].exec.is_absolute());
    drop(l);
    let _ = fs::remove_dir_all(&rel);
}
