fn main() {
    let p = weblo_js::JsPage::load(&std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap()).unwrap();
    p.advance(1000);
    for l in p.console().iter().filter(|l| !l.starts_with("[log]")).take(10) { println!("{}", &l[..l.len().min(400)]); }
    for q in std::env::args().skip(2) { println!("{q} => {}", p.eval(&q).unwrap_or_else(|e| format!("ERR {e}"))); }
}
