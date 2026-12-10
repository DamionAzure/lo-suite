//! Weblo-JS: QuickJS bound to a Weblo [`Document`].
//!
//! The Rust side exposes a small set of primitives that work on node ids (`__h.*`). A JavaScript
//! shim (`dom.js`) builds the DOM API on top of them: `Node`/`Element`, events, `classList`,
//! timers, storage, and the other globals scripts expect. Everything is single-threaded and
//! deterministic: timers only fire when you call [`JsPage::advance`].
//!
//! ```no_run
//! let mut p = weblo_js::JsPage::load("<p id=a>hi</p><script>document.getElementById('a').textContent='yo'</script>").unwrap();
//! p.advance(0);
//! assert_eq!(p.eval("document.body.textContent").unwrap(), "yo");
//! ```

use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use rquickjs::{CatchResultExt, Context, Ctx, Exception, Function, Object, Runtime};
use weblo::dom::{Namespace, NodeKind};
use weblo::{Document, NodeId};

const DOM_JS: &str = include_str!("dom.js");

/// Host hooks for [`JsPage::load_with`].
#[derive(Default)]
pub struct LoadOptions {
    /// JSON object (`{"key":"value"}`) loaded into `localStorage` before any script runs.
    pub storage: Option<String>,
    /// When set to `true` (from any thread) running JavaScript is aborted at the next opportunity, so a
    /// runaway script cannot make the host hang on shutdown. Later calls then fail until it is cleared.
    pub interrupt: Option<Arc<AtomicBool>>,
    /// Called with a short message ("running script 3/9: ...") as boot progresses.
    pub progress: Option<Box<dyn Fn(&str)>>,
}

pub struct JsPage {
    // `ctx` must drop before `rt`.
    ctx: Context,
    rt: Runtime,
    doc: Rc<RefCell<Document>>,
    version: Rc<Cell<u64>>,
    console: Rc<RefCell<Vec<String>>>,
}

fn nid(i: i32) -> Option<NodeId> {
    if i < 0 { None } else { Some(NodeId::from_index(i as usize)) }
}
fn ix(n: NodeId) -> i32 {
    n.index() as i32
}
fn opt(n: Option<NodeId>) -> i32 {
    n.map(ix).unwrap_or(-1)
}

impl JsPage {
    /// Parse `html`, install the DOM, run every classic `<script>` in order, then fire
    /// `DOMContentLoaded` and `load`. Script errors are collected (see [`JsPage::console`]), not fatal.
    pub fn load(html: &str) -> Result<JsPage, String> {
        Self::load_with(html, LoadOptions::default())
    }

    /// [`JsPage::load`] with persistent storage, an interrupt flag and boot progress reporting.
    pub fn load_with(html: &str, opts: LoadOptions) -> Result<JsPage, String> {
        let doc = Rc::new(RefCell::new(weblo::html::parse(html)));
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(1 << 30);
        rt.set_max_stack_size(8 << 20);
        if let Some(flag) = opts.interrupt.clone() {
            rt.set_interrupt_handler(Some(Box::new(move || flag.load(Ordering::Relaxed))));
        }
        let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
        let version = Rc::new(Cell::new(0u64));
        let console = Rc::new(RefCell::new(Vec::new()));
        let page = JsPage { ctx, rt, doc, version, console };
        page.install()?;
        if let Some(json) = &opts.storage {
            let q = format!("__storeLoad({})", json_str(json));
            page.ctx.with(|ctx| {
                if let Err(e) = ctx.eval::<(), _>(q.as_str()).catch(&ctx) {
                    page.console.borrow_mut().push(format!("[error] storage: {e}"));
                }
            });
        }
        page.run_scripts(opts.progress.as_deref());
        Ok(page)
    }

    fn install(&self) -> Result<(), String> {
        let (doc, ver, con) = (self.doc.clone(), self.version.clone(), self.console.clone());
        self.ctx
            .with(|ctx| -> Result<(), String> {
                let h = Object::new(ctx.clone()).map_err(|e| e.to_string())?;
                macro_rules! reg {
                    ($name:expr, $f:expr) => {
                        h.set($name, Function::new(ctx.clone(), $f).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                    };
                }
                let d = doc.clone();
                reg!("root", move || ix(d.borrow().root()));
                let d = doc.clone();
                reg!("kind", move |i: i32| -> i32 {
                    let d = d.borrow();
                    let n = nid(i).unwrap();
                    match d.kind(n) {
                        NodeKind::Element(_) => 1,
                        NodeKind::Text(_) => 3,
                        NodeKind::Comment(_) => 8,
                        NodeKind::Document => if n == d.root() { 9 } else { 11 },
                        NodeKind::Doctype { .. } => 10,
                    }
                });
                let d = doc.clone();
                reg!("tag", move |i: i32| -> Option<String> {
                    let d = d.borrow();
                    match d.kind(nid(i)?) {
                        NodeKind::Element(e) => Some(e.name.clone()),
                        NodeKind::Doctype { name, .. } => Some(name.clone()),
                        _ => None,
                    }
                });
                let d = doc.clone();
                reg!("isHtml", move |i: i32| -> bool {
                    d.borrow().element(nid(i).unwrap()).is_some_and(|e| e.ns == Namespace::Html)
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("createElement", move |tag: String, ns: rquickjs::function::Opt<String>| -> i32 {
                    v.set(v.get() + 1);
                    let n = match ns.0.as_deref() {
                        Some("svg") | Some("http://www.w3.org/2000/svg") => Namespace::Svg,
                        _ => Namespace::Html,
                    };
                    let name = if n == Namespace::Html { tag.to_ascii_lowercase() } else { tag };
                    ix(d.borrow_mut().create_element(&name, n))
                });
                let d = doc.clone();
                reg!("createText", move |s: String| ix(d.borrow_mut().create(NodeKind::Text(s))));
                let d = doc.clone();
                reg!("createComment", move |s: String| ix(d.borrow_mut().create(NodeKind::Comment(s))));
                let d = doc.clone();
                reg!("createFragment", move || ix(d.borrow_mut().create(NodeKind::Document)));
                let d = doc.clone();
                reg!("createDocument", move || {
                    // a detached html/head/body tree under its own Document-kind node (createHTMLDocument)
                    let mut d = d.borrow_mut();
                    let r = d.create(NodeKind::Document);
                    let html = d.create_element("html", Namespace::Html);
                    let head = d.create_element("head", Namespace::Html);
                    let body = d.create_element("body", Namespace::Html);
                    d.append(r, html);
                    d.append(html, head);
                    d.append(html, body);
                    ix(r)
                });
                let d = doc.clone();
                reg!("parent", move |i: i32| opt(d.borrow().parent(nid(i).unwrap())));
                let d = doc.clone();
                reg!("children", move |i: i32| -> Vec<i32> {
                    d.borrow().children(nid(i).unwrap()).iter().map(|&c| ix(c)).collect()
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("insertBefore", move |p: i32, c: i32, before: i32| {
                    v.set(v.get() + 1);
                    let mut d = d.borrow_mut();
                    let c = nid(c).unwrap();
                    d.detach(c);
                    d.insert_before(nid(p).unwrap(), c, nid(before));
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("detach", move |i: i32| {
                    v.set(v.get() + 1);
                    d.borrow_mut().detach(nid(i).unwrap());
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("clear", move |i: i32| {
                    v.set(v.get() + 1);
                    d.borrow_mut().clear_children(nid(i).unwrap());
                });
                let d = doc.clone();
                reg!("text", move |i: i32| -> String {
                    let d = d.borrow();
                    let n = nid(i).unwrap();
                    match d.kind(n) {
                        NodeKind::Text(t) | NodeKind::Comment(t) => t.clone(),
                        _ => d.text_content(n),
                    }
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("setText", move |i: i32, s: String| {
                    v.set(v.get() + 1);
                    let mut d = d.borrow_mut();
                    let n = nid(i).unwrap();
                    if matches!(d.kind(n), NodeKind::Text(_) | NodeKind::Comment(_)) {
                        d.set_character_data(n, &s);
                    } else {
                        d.clear_children(n);
                        d.insert_text(n, None, &s);
                    }
                });
                let d = doc.clone();
                reg!("getAttr", move |i: i32, name: String| -> Option<String> {
                    d.borrow().element(nid(i)?)?.attr(&name.to_ascii_lowercase()).map(str::to_string)
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("setAttr", move |i: i32, name: String, val: String| {
                    v.set(v.get() + 1);
                    if let Some(e) = d.borrow_mut().element_mut(nid(i).unwrap()) {
                        e.set_attr(&name.to_ascii_lowercase(), &val);
                    }
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("removeAttr", move |i: i32, name: String| {
                    v.set(v.get() + 1);
                    let name = name.to_ascii_lowercase();
                    if let Some(e) = d.borrow_mut().element_mut(nid(i).unwrap()) {
                        e.attrs.retain(|a| a.name != name);
                    }
                });
                let d = doc.clone();
                reg!("attrNames", move |i: i32| -> Vec<String> {
                    d.borrow().element(nid(i).unwrap()).map(|e| e.attrs.iter().map(|a| a.name.clone()).collect()).unwrap_or_default()
                });
                let d = doc.clone();
                reg!("innerHTML", move |i: i32| d.borrow().inner_html(nid(i).unwrap()));
                let d = doc.clone();
                reg!("outerHTML", move |i: i32| d.borrow().outer_html(nid(i).unwrap()));
                let (d, v) = (doc.clone(), ver.clone());
                reg!("setInnerHTML", move |i: i32, html: String| {
                    v.set(v.get() + 1);
                    let mut d = d.borrow_mut();
                    let n = nid(i).unwrap();
                    d.clear_children(n);
                    for k in d.parse_fragment(&html) {
                        d.append(n, k);
                    }
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("parseFragment", move |html: String| -> Vec<i32> {
                    v.set(v.get() + 1);
                    d.borrow_mut().parse_fragment(&html).into_iter().map(ix).collect()
                });
                let (d, v) = (doc.clone(), ver.clone());
                reg!("clone", move |i: i32, deep: bool| -> i32 {
                    v.set(v.get() + 1);
                    let mut d = d.borrow_mut();
                    let src = d.clone();
                    ix(d.import_node(&src, nid(i).unwrap(), deep))
                });
                let d = doc.clone();
                reg!("qsa", move |c: Ctx<'_>, root: i32, sel: String| -> rquickjs::Result<Vec<i32>> {
                    d.borrow()
                        .query_selector_all_in(nid(root).unwrap(), &sel)
                        .map(|v| v.into_iter().map(ix).collect())
                        .map_err(|e| Exception::throw_message(&c, &format!("SyntaxError: '{sel}' is not a valid selector ({e:?})")))
                });
                let d = doc.clone();
                reg!("matches", move |c: Ctx<'_>, i: i32, sel: String| -> rquickjs::Result<bool> {
                    d.borrow()
                        .matches_selector(nid(i).unwrap(), &sel)
                        .map_err(|e| Exception::throw_message(&c, &format!("SyntaxError: '{sel}' is not a valid selector ({e:?})")))
                });
                let ver2 = ver.clone();
                reg!("version", move || ver2.get() as f64);
                let con2 = con.clone();
                reg!("log", move |level: String, msg: String| {
                    con2.borrow_mut().push(format!("[{level}] {msg}"));
                });
                ctx.globals().set("__h", h).map_err(|e| e.to_string())?;
                ctx.eval::<(), _>(DOM_JS).catch(&ctx).map_err(|e| format!("dom.js: {e}"))?;
                Ok(())
            })
    }

    fn run_scripts(&self, progress: Option<&dyn Fn(&str)>) {
        let scripts: Vec<(i32, String)> = {
            let d = self.doc.borrow();
            d.get_elements_by_tag_name("script")
                .into_iter()
                .filter(|&n| {
                    let e = d.element(n).unwrap();
                    e.attr("src").is_none()
                        && e.attr("type").is_none_or(|t| {
                            let t = t.trim().to_ascii_lowercase();
                            t.is_empty() || t == "text/javascript" || t == "application/javascript"
                        })
                })
                .map(|n| (ix(n), d.text_content(n)))
                .collect()
        };
        let total = scripts.len();
        for (n, (id, src)) in scripts.into_iter().enumerate() {
            if let Some(f) = progress {
                f(&format!("running script {}/{} ({} KB)", n + 1, total, src.len() / 1024));
            }
            self.ctx.with(|ctx| {
                let _ = ctx.globals().set("__cur", id);
                if let Err(e) = ctx.eval::<(), _>(src.as_str()).catch(&ctx) {
                    self.console.borrow_mut().push(format!("[error] script #{id}: {e}"));
                }
            });
            self.pump();
        }
        self.ctx.with(|ctx| {
            if let Err(e) = ctx.eval::<(), _>("__boot_done()").catch(&ctx) {
                self.console.borrow_mut().push(format!("[error] load: {e}"));
            }
        });
        self.pump();
        self.advance(2); // DOMContentLoaded handlers + the later `load`
    }

    fn pump(&self) {
        while let Ok(true) = self.rt.execute_pending_job() {}
    }

    /// Evaluate `src` and return the result as a string (`String(value)`).
    pub fn eval(&self, src: &str) -> Result<String, String> {
        let r = self.ctx.with(|ctx| {
            ctx.eval::<rquickjs::Value, _>(src).catch(&ctx).map_err(|e| e.to_string()).and_then(|v| {
                let s: Function = ctx.globals().get("String").map_err(|e| e.to_string())?;
                s.call::<_, String>((v,)).map_err(|e| e.to_string())
            })
        });
        self.pump();
        r
    }

    /// Move virtual time forward `ms` milliseconds, running due timers and promise jobs.
    pub fn advance(&self, ms: u32) {
        self.ctx.with(|ctx| {
            if let Err(e) = ctx.eval::<(), _>(format!("__advance({ms})")).catch(&ctx) {
                self.console.borrow_mut().push(format!("[error] timer: {e}"));
            }
        });
        self.pump();
    }

    /// Dispatch a `click` on the first element matching `selector`. Returns false if none matched.
    pub fn click(&self, selector: &str) -> bool {
        let q = format!("(function(){{var e=document.querySelector({});if(!e)return false;e.click();return true}})()", json(selector));
        let r = self.eval(&q).map(|s| s == "true").unwrap_or(false);
        r
    }

    /// Set a form control's value (`"1"`/`"0"` for check boxes and radios) and fire `input` + `change`,
    /// keeping the `value`/`checked` attributes in step so the DOM shows what the user did.
    pub fn set_value(&self, node: NodeId, value: &str) {
        let (id, v) = (node.index(), json(value));
        let _ = self.eval(&format!("(function(){{var e=__wrap({id});if(!e)return;var t=(e.type||'').toLowerCase();if(t==='checkbox'||t==='radio'){{var on=({v}==='1');if(t==='radio'&&on&&e.name){{var g=document.querySelectorAll('input[type=radio]');for(var i=0;i<g.length;i++){{if(g[i]!==e&&g[i].name===e.name){{g[i].checked=false;g[i].removeAttribute('checked')}}}}}}e.checked=on;if(on)e.setAttribute('checked','');else e.removeAttribute('checked');}}else{{e.value={v};if(e.tagName!=='TEXTAREA')e.setAttribute('value',{v});}}e.dispatchEvent(new Event('input',{{bubbles:true}}));e.dispatchEvent(new Event('change',{{bubbles:true}}));}})()"));
    }

    /// Step a `<select>` to its next option (wrapping), firing `input` + `change`.
    pub fn select_next(&self, node: NodeId) {
        let id = node.index();
        let _ = self.eval(&format!("(function(){{var s=__wrap({id});var o=s.querySelectorAll('option');if(!o.length)return;var c=0;for(var i=0;i<o.length;i++)if(o[i].hasAttribute('selected'))c=i;var n=(c+1)%o.length;for(var i=0;i<o.length;i++){{if(i===n){{o[i].setAttribute('selected','');o[i].selected=true}}else{{o[i].removeAttribute('selected');o[i].selected=false}}}}s.value=o[n].value;s.dispatchEvent(new Event('input',{{bubbles:true}}));s.dispatchEvent(new Event('change',{{bubbles:true}}))}})()"));
    }

    /// Tell the page how big its window is (pixels): `innerWidth`/`innerHeight`, `clientWidth`, a `resize` event.
    pub fn set_viewport(&self, w: f32, h: f32) {
        let _ = self.eval(&format!("__resize({}, {})", w.round(), h.round()));
    }

    /// Dispatch a `click` on a DOM node (what a tap on it would do). Returns `false` if a handler called
    /// `preventDefault()`, so the host knows not to follow a link.
    pub fn click_node(&self, node: NodeId) -> bool {
        self.eval(&format!("__click({})", node.index())).map(|s| s != "false").unwrap_or(true)
    }

    /// The `localStorage` contents as a JSON object if they changed since the last call (or since load), else `None`.
    pub fn take_storage(&self) -> Option<String> {
        self.ctx.with(|ctx| ctx.eval::<Option<String>, _>("__storeTake()").catch(&ctx).ok().flatten())
    }

    /// Bumps whenever the DOM changes. Compare with an earlier value to know when to re-layout.
    pub fn version(&self) -> u64 {
        self.version.get()
    }

    pub fn document(&self) -> Ref<'_, Document> {
        self.doc.borrow()
    }

    /// Drain console output and script errors collected so far.
    pub fn console(&self) -> Vec<String> {
        std::mem::take(&mut *self.console.borrow_mut())
    }
}

fn json_str(s: &str) -> String {
    json(s)
}

fn json(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\u{2028}' => o.push_str("\\u2028"),
            '\u{2029}' => o.push_str("\\u2029"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[allow(dead_code)]
fn _unused(_: Ctx<'_>) {}
