//! `lo-link` (what other programs use to join in) must stay in step with the board the suite itself uses.
use cstlo_vexlo::social;
use vexlo::bus;

#[test]
fn both_sides_read_what_the_other_writes() {
    assert_eq!(lo_link::config_dir(), vexlo::settings::config_dir());
    let dir = std::env::temp_dir().join(format!("lo-link-both-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut ours = bus::Listener::open(&dir);
    ours.ignore_own = false;
    assert!(lo_link::send_in(&dir, "pet-say", "hello\tthere\n").unwrap());
    let got = ours.poll();
    assert_eq!((got[0].kind.as_str(), got[0].text.as_str()), ("pet-say", "hello there"));

    // one test process is both sides, so give the line another program's number
    let mut theirs = lo_link::Listener::open_in(&dir);
    bus::send(&dir, social::AT, &social::at_text("Big Pip", -40.4, true)).unwrap();
    let file = dir.join("bus.log");
    let text = std::fs::read_to_string(&file).unwrap().replace(&format!("\t{}\t", std::process::id()), "\t1\t");
    std::fs::write(&file, text).unwrap();
    let heard: Vec<lo_link::Event> = theirs.poll().iter().map(lo_link::Message::event).collect();
    assert_eq!(heard, [lo_link::Event::PetAt { name: "Big Pip".into(), x: -40, asleep: true }]);
    assert_eq!((social::HELLO, social::TAG), ("pet-hello", "pet-tag"));
    let _ = std::fs::remove_dir_all(&dir);
}
