use std::time::Instant;
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let s = std::fs::read_to_string(&p).unwrap();
    let t = Instant::now();
    let page = weblo::style::Page::from_html(&s, weblo::style::MediaEnv::default());
    println!("parse+cascade {:?}, nodes {}", t.elapsed(), page.document.len());
    for (src, body) in page.scripts() { println!("script src={:?} len={}", src, body.len()); }
    println!("passages {}", page.document.get_elements_by_tag_name("tw-passagedata").len());
}
