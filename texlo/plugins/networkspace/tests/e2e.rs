use std::net::TcpListener;
use std::process::{Child, Command};
use std::time::Duration;
use texlo_core::{hub::Hub, reg::Store};
use texlo_networkspace::{run_line, MemKv, Shell};

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

#[test]
fn alias_set_with_infer_matches_the_sketch() {
    let kv = MemKv::default();
    let out = run_line("alias testing set youtube, google, mywebsiteheyhey --infer .com", &kv);
    assert!(out.starts_with("networkspace alias testing successfully set!"), "{out}");
    assert!(out.contains("youtube.com, google.com, mywebsiteheyhey.com"), "{out}");
    // aliases listing + bad input
    assert!(run_line("aliases", &kv).contains("testing -> youtube.com, google.com, mywebsiteheyhey.com"));
    assert!(run_line("alias bad name set x", &kv).starts_with("error: usage"));
    assert!(run_line("ping", &kv).starts_with("error: usage"));
    // infer leaves complete hosts, ports and localhost alone
    let out = run_line("alias mix set a, b.org, 127.0.0.1:80, localhost --infer com", &kv);
    assert!(out.contains("a.com, b.org, 127.0.0.1:80, localhost"), "{out}");
}

#[test]
fn separate_plugin_process_pings_an_alias_over_the_hub() {
    // a real listener to ping, and a port nobody listens on
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let up = listener.local_addr().unwrap();
    std::thread::spawn(move || for _ in listener.incoming() {});

    let hub_name = format!("texlo-ns-{}", std::process::id());
    Hub::new(Store::in_memory().unwrap()).start(&hub_name).unwrap();

    // the plugin is just a native executable
    let _plugin = Kill(
        Command::new(env!("CARGO_BIN_EXE_networkspace"))
            .env("TEXLO_HUB", &hub_name)
            .spawn()
            .unwrap(),
    );
    std::thread::sleep(Duration::from_millis(600));

    let mut shell = Shell::connect(&hub_name).unwrap();
    let t = Duration::from_secs(10);
    let out = shell.run(&format!("alias testing set {up}, 127.0.0.1:1"), t).unwrap();
    assert!(out.contains("successfully set"), "{out}");

    let out = shell.run("ping testing", t).unwrap();
    println!("{out}");
    assert!(out.contains("ping testing (2 hosts)"), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[1].contains(&up.to_string()) && lines[1].contains(" ms"), "{out}");
    assert!(lines[2].contains("127.0.0.1:1") && lines[2].contains("FAILED"), "{out}");

    // a second shell sees the same aliases: state is shared through the hub
    let mut other = Shell::connect(&hub_name).unwrap();
    assert!(other.run("aliases", t).unwrap().contains("testing ->"));
}

/// The whole story: install the plugin into a plugins folder, let the
/// launcher start it, talk to it, kill it, watch it come back.
#[test]
fn launcher_installs_runs_and_revives_the_real_plugin() {
    use texlo_x::{Launcher, State};

    let dir = std::env::temp_dir().join(format!("texlo-ns-plugins-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let p = dir.join("networkspace");
    std::fs::create_dir_all(&p).unwrap();
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/plugin.toml"), p.join("plugin.toml")).unwrap();
    std::fs::copy(
        env!("CARGO_BIN_EXE_networkspace"),
        p.join(format!("networkspace{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();

    let hub_name = format!("texlo-launch-{}", std::process::id());
    Hub::new(Store::in_memory().unwrap()).start(&hub_name).unwrap();

    let mut launcher = Launcher::new(&hub_name, &dir);
    assert!(launcher.errors().is_empty(), "{:?}", launcher.errors());
    for (name, r) in launcher.start_autostart() {
        r.unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(launcher.status()[0].state, State::Running);

    let mut shell = Shell::connect(&hub_name).unwrap();
    let t = Duration::from_secs(10);
    assert!(shell.run("alias web set 127.0.0.1:1 --infer .com", t).unwrap().contains("successfully set"));

    // kill the plugin behind the launcher's back; it must come back on its own
    let old_pid = launcher.status()[0].pid.unwrap();
    #[cfg(unix)]
    {
        Command::new("kill").arg("-9").arg(old_pid.to_string()).status().unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            let s = &launcher.status()[0];
            if s.state == State::Running && s.pid != Some(old_pid) {
                break;
            }
            assert!(std::time::Instant::now() < end, "plugin was not revived: {:?}", s);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(launcher.status()[0].restarts, 1);
        std::thread::sleep(Duration::from_millis(700)); // let the new process subscribe
        // state survived the crash: aliases live in the hub, not in the plugin
        assert!(shell.run("aliases", t).unwrap().contains("web -> 127.0.0.1:1"));
    }
    let _ = old_pid;
    launcher.shutdown();
}

#[test]
fn aliases_are_plain_files_in_the_plugins_own_folder_and_survive_a_restart() {
    use texlo_core::client::Client;
    let dir = std::env::temp_dir().join(format!("texlo-ns-data-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let first = format!("texlo-ns-save-a-{}", std::process::id());
    Hub::new(Store::open(&dir).unwrap()).start(&first).unwrap();
    let h = Client::connect(&first, "t").unwrap().handle();
    let out = run_line("alias web set youtube, google --infer .com", &h);
    assert!(out.contains("successfully set"), "{out}");
    assert!(dir.join("networkspace/alias/web.txv").exists(), "one file per alias, in the plugin's own folder");
    assert!(dir.join("networkspace/aliases.txv").exists());

    // Texlo restarts: a new hub over the same folder
    let second = format!("texlo-ns-save-b-{}", std::process::id());
    Hub::new(Store::open(&dir).unwrap()).start(&second).unwrap();
    let h2 = Client::connect(&second, "t").unwrap().handle();
    assert!(run_line("aliases", &h2).contains("web -> youtube.com, google.com"));

    // the command traffic that carried it never touched the disk
    let all: Vec<String> = walk(&dir);
    assert!(all.iter().all(|f| f.starts_with("networkspace/alias") || f == "networkspace/aliases.txv"), "{all:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    fn go(d: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { go(&p, base, out) } else { out.push(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/")) }
        }
    }
    let mut v = vec![];
    go(dir, dir, &mut v);
    v.sort();
    v
}
