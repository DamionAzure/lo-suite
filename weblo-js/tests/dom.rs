use weblo_js::JsPage;

fn page(body: &str) -> JsPage {
    let p = JsPage::load(body).unwrap();
    let c = p.console();
    assert!(c.iter().all(|l| !l.starts_with("[error]")), "{c:?}");
    p
}

#[test]
fn script_edits_dom() {
    let p = page("<p id=a>hi</p><script>document.getElementById('a').textContent='yo'</script>");
    assert_eq!(p.eval("document.querySelector('p').textContent").unwrap(), "yo");
}

#[test]
fn create_append_query_and_classes() {
    let p = page("<div id=r></div>");
    p.eval("var d=document.createElement('span');d.className='a b';d.id='x';document.getElementById('r').appendChild(d);d.classList.toggle('a');").unwrap();
    assert_eq!(p.eval("document.querySelector('#r > span.b').id").unwrap(), "x");
    assert_eq!(p.eval("document.querySelectorAll('.a').length").unwrap(), "0");
    assert!(p.document().to_html().contains("<span class=\"b\" id=\"x\">") || p.document().to_html().contains("id=\"x\""));
}

#[test]
fn inner_html_remove_and_clone() {
    let p = page("<ul id=l><li>1</li></ul>");
    p.eval("var l=document.getElementById('l');l.innerHTML='<li>a</li><li>b<b>!</b></li>';var c=l.cloneNode(true);c.id='c';document.body.appendChild(c);l.removeChild(l.firstChild)").unwrap();
    assert_eq!(p.eval("document.getElementById('l').textContent").unwrap(), "b!");
    assert_eq!(p.eval("document.getElementById('c').children.length").unwrap(), "2");
}

#[test]
fn events_bubble_and_timers_are_virtual() {
    let p = page("<div id=o><button id=b>x</button></div>");
    p.eval("var log=[];document.getElementById('o').addEventListener('click',function(e){log.push(e.target.id+'>'+this.id)});document.addEventListener('click',function(){log.push('doc')});setTimeout(function(){log.push('t100')},100);setTimeout(function(){log.push('t10')},10);").unwrap();
    assert!(p.click("#b"));
    assert_eq!(p.eval("log.join()").unwrap(), "b>o,doc");
    p.advance(50);
    assert_eq!(p.eval("log.join()").unwrap(), "b>o,doc,t10");
    p.advance(60);
    assert_eq!(p.eval("log.join()").unwrap(), "b>o,doc,t10,t100");
}

#[test]
fn version_bumps_on_change_and_errors_are_collected() {
    let p = page("<p></p>");
    let v = p.version();
    p.eval("document.querySelector('p').setAttribute('x','1')").unwrap();
    assert!(p.version() > v);
    assert!(p.eval("document.querySelector('p[')").is_err());
    let q = JsPage::load("<script>throw new Error('boom')</script>").unwrap();
    assert!(q.console().iter().any(|l| l.contains("boom")));
}

#[test]
fn local_storage_loads_and_reports_changes() {
    use weblo_js::{JsPage, LoadOptions};
    let p = JsPage::load_with(
        "<script>var seen = localStorage.getItem('a');</script>",
        LoadOptions { storage: Some(r#"{"a":"1","b":"two"}"#.into()), ..Default::default() },
    )
    .unwrap();
    assert_eq!(p.eval("seen").unwrap(), "1");
    assert_eq!(p.take_storage(), None, "loading is not a change");
    p.eval("localStorage.setItem('c','3'); localStorage.removeItem('a')").unwrap();
    let out = p.take_storage().expect("dirty after a write");
    assert!(out.contains(r#""c":"3""#) && out.contains(r#""b":"two""#) && !out.contains(r#""a""#), "{out}");
    assert_eq!(p.take_storage(), None, "taking clears the dirty flag");
}

#[test]
fn interrupt_flag_stops_a_runaway_script() {
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    use weblo_js::{JsPage, LoadOptions};
    let flag = Arc::new(AtomicBool::new(false));
    let p = JsPage::load_with("<p>x</p>", LoadOptions { interrupt: Some(flag.clone()), ..Default::default() }).unwrap();
    let f2 = flag.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        f2.store(true, Ordering::Relaxed);
    });
    let r = p.eval("while(true){}");
    t.join().unwrap();
    assert!(r.is_err(), "the loop was aborted, not completed");
}
