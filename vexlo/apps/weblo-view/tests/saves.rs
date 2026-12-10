//! A page's localStorage survives being closed and reopened through Stolo.
use weblo_view::WebView;

#[test]
fn local_storage_survives_reopening_the_view() {
    let d = std::env::temp_dir().join(format!("weblo-saves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let html = "<script>localStorage.setItem('runs', (+localStorage.getItem('runs') || 0) + 1); window.out = localStorage.runs;</script><p>x</p>";
    for want in ["1", "2", "3"] {
        let v = WebView::interactive_with(html.into(), stolo::Stolo::open(&d).area("page")).unwrap();
        assert_eq!(v.js().unwrap().eval("window.out").unwrap(), want);
        // dropping the view saves
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn changes_made_later_are_saved_by_persist_and_not_when_nothing_changed() {
    let d = std::env::temp_dir().join(format!("weblo-saves2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let area = stolo::Stolo::open(&d).area("page");
    let v = WebView::interactive_with("<p>x</p>".into(), area.clone()).unwrap();
    assert!(area.is_empty());
    v.js().unwrap().eval("localStorage.setItem('slot', 'héllo \"1\"')").unwrap();
    v.persist();
    assert_eq!(stolo::Stolo::open(&d).area("page").get("slot").as_deref(), Some("héllo \"1\""));
    let _ = std::fs::remove_dir_all(&d);
}
