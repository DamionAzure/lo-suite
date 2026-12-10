// DOM + browser globals on top of the Rust primitives in __h (node ids in, node ids out).
(function (g) {
  "use strict";
  const H = g.__h;
  const wrappers = new Map();
  const NS_HTML = "http://www.w3.org/1999/xhtml", NS_SVG = "http://www.w3.org/2000/svg";

  // ---- events ---------------------------------------------------------------------------
  class Event {
    constructor(type, init) {
      init = init || {};
      this.type = String(type); this.bubbles = !!init.bubbles; this.cancelable = !!init.cancelable;
      this.composed = !!init.composed; this.defaultPrevented = false; this.target = null; this.currentTarget = null;
      this.eventPhase = 0; this.timeStamp = g.performance.now(); this.isTrusted = false;
      this._stop = false; this._stopNow = false;
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = true; this._stopNow = true; }
    composedPath() { return this._path || []; }
    initEvent(t, b, c) { this.type = t; this.bubbles = !!b; this.cancelable = !!c; }
  }
  class UIEvent extends Event { constructor(t, i) { super(t, i); i = i || {}; this.detail = i.detail || 0; this.view = i.view || null; } }
  class MouseEvent extends UIEvent {
    constructor(t, i) { super(t, i); i = i || {}; this.button = i.button || 0; this.buttons = i.buttons || 0; this.clientX = i.clientX || 0; this.clientY = i.clientY || 0;
      this.pageX = this.clientX; this.pageY = this.clientY; this.screenX = 0; this.screenY = 0; this.which = (i.button || 0) + 1;
      this.ctrlKey = !!i.ctrlKey; this.shiftKey = !!i.shiftKey; this.altKey = !!i.altKey; this.metaKey = !!i.metaKey; this.relatedTarget = i.relatedTarget || null; }
  }
  class KeyboardEvent extends UIEvent {
    constructor(t, i) { super(t, i); i = i || {}; this.key = i.key || ""; this.code = i.code || ""; this.keyCode = i.keyCode || 0; this.which = i.which || i.keyCode || 0;
      this.ctrlKey = !!i.ctrlKey; this.shiftKey = !!i.shiftKey; this.altKey = !!i.altKey; this.metaKey = !!i.metaKey; this.repeat = !!i.repeat; }
  }
  class CustomEvent extends Event { constructor(t, i) { super(t, i); this.detail = (i && i.detail) !== undefined ? i.detail : null; } }
  class FocusEvent extends UIEvent {}
  class InputEvent extends UIEvent {}
  class TouchEvent extends UIEvent {}
  class PointerEvent extends MouseEvent {}
  class WheelEvent extends MouseEvent {}
  class HashChangeEvent extends Event {}
  class PopStateEvent extends Event {}
  class StorageEvent extends Event {}
  class ProgressEvent extends Event {}

  class EventTarget {
    _l() { return this.__ev || (this.__ev = {}); }
    addEventListener(type, fn, opts) {
      if (!fn) return;
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      const once = !!(opts && typeof opts === "object" && opts.once);
      const list = this._l()[type] || (this._l()[type] = []);
      if (list.some((l) => l.fn === fn && l.capture === capture)) return;
      list.push({ fn, capture, once });
    }
    removeEventListener(type, fn, opts) {
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      const list = this._l()[type]; if (!list) return;
      const i = list.findIndex((l) => l.fn === fn && l.capture === capture);
      if (i >= 0) list.splice(i, 1);
    }
    _parentTarget() { return null; }
    dispatchEvent(ev) {
      ev.target = this; ev.isTrusted = false;
      const path = []; for (let t = this; t; t = t._parentTarget()) path.push(t);
      ev._path = path;
      const call = (t, phase) => {
        const list = t.__ev && t.__ev[ev.type]; if (!list) return;
        ev.currentTarget = t; ev.eventPhase = phase;
        for (const l of list.slice()) {
          if (l.capture !== (phase === 1) && phase !== 2) continue;
          if (l.once) t.removeEventListener(ev.type, l.fn, l.capture);
          try { typeof l.fn === "function" ? l.fn.call(t, ev) : l.fn.handleEvent(ev); } catch (e) { H.log("error", "listener (" + ev.type + "): " + (e && e.stack || e)); }
          if (ev._stopNow) return;
        }
      };
      for (let i = path.length - 1; i > 0 && !ev._stop; i--) call(path[i], 1);
      if (!ev._stop) { call(path[0], 2); const on = path[0]["on" + ev.type]; if (typeof on === "function" && !ev._stopNow) { ev.currentTarget = path[0]; try { on.call(path[0], ev); } catch (e) { H.log("error", String(e)); } } }
      if (ev.bubbles) for (let i = 1; i < path.length && !ev._stop; i++) { call(path[i], 3); const on = path[i]["on" + ev.type]; if (typeof on === "function" && !ev._stopNow) { ev.currentTarget = path[i]; try { on.call(path[i], ev); } catch (e) { H.log("error", String(e)); } } }
      ev.currentTarget = null; ev.eventPhase = 0;
      return !ev.defaultPrevented;
    }
  }

  // ---- nodes ----------------------------------------------------------------------------
  const arr = (ids) => ids.map(wrap);
  class Node extends EventTarget {
    constructor(id) { super(); this.__id = id; }
    get nodeType() { return H.kind(this.__id); }
    get ownerDocument() { return this.nodeType === 9 ? null : document; }
    get parentNode() { const p = H.parent(this.__id); return p < 0 ? null : wrap(p); }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    _parentTarget() { const p = this.parentNode; if (p) return p; return this.nodeType === 9 && this.__id === 0 ? g : null; }
    get childNodes() { return arr(H.children(this.__id)); }
    get firstChild() { const c = H.children(this.__id); return c.length ? wrap(c[0]) : null; }
    get lastChild() { const c = H.children(this.__id); return c.length ? wrap(c[c.length - 1]) : null; }
    get nextSibling() { const p = H.parent(this.__id); if (p < 0) return null; const c = H.children(p); const i = c.indexOf(this.__id); return i + 1 < c.length ? wrap(c[i + 1]) : null; }
    get previousSibling() { const p = H.parent(this.__id); if (p < 0) return null; const c = H.children(p); const i = c.indexOf(this.__id); return i > 0 ? wrap(c[i - 1]) : null; }
    get isConnected() { let n = this.__id; for (;;) { const p = H.parent(n); if (p < 0) return n === 0; n = p; } }
    hasChildNodes() { return H.children(this.__id).length > 0; }
    get textContent() { return this.nodeType === 9 || this.nodeType === 10 ? null : H.text(this.__id); }
    set textContent(v) { H.setText(this.__id, v == null ? "" : String(v)); }
    get nodeValue() { const t = this.nodeType; return t === 3 || t === 8 ? H.text(this.__id) : null; }
    set nodeValue(v) { const t = this.nodeType; if (t === 3 || t === 8) H.setText(this.__id, String(v)); }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      if (c.nodeType === 11) { for (const k of H.children(c.__id)) H.insertBefore(this.__id, k, ref ? ref.__id : -1); return c; }
      H.insertBefore(this.__id, c.__id, ref ? ref.__id : -1); return c;
    }
    removeChild(c) { if (H.parent(c.__id) !== this.__id) throw new DOMException("The node to be removed is not a child of this node.", "NotFoundError"); H.detach(c.__id); return c; }
    replaceChild(n, o) { this.insertBefore(n, o); this.removeChild(o); return o; }
    cloneNode(deep) { return wrap(H.clone(this.__id, !!deep)); }
    contains(o) { for (let n = o; n; n = n.parentNode) if (n === this) return true; return false; }
    compareDocumentPosition(o) {
      if (o === this) return 0;
      const anc = (n) => { const a = []; for (; n; n = n.parentNode) a.unshift(n); return a; };
      const a = anc(this), b = anc(o);
      if (a[0] !== b[0]) return 1 | 32;
      if (b.includes(this) && a.length < b.length) return 16 | 4;
      if (a.includes(o)) return 8 | 2;
      let i = 0; while (a[i] === b[i]) i++;
      const sibs = H.children(a[i - 1].__id);
      return sibs.indexOf(a[i].__id) < sibs.indexOf(b[i].__id) ? 4 : 2;
    }
    isEqualNode(o) { return !!o && this.nodeType === o.nodeType && H.outerHTML(this.__id) === H.outerHTML(o.__id); }
    isSameNode(o) { return o === this; }
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; }
    normalize() {}
    lookupNamespaceURI() { return null; }
  }
  for (const [k, v] of Object.entries({ ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11,
    DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16 })) Node[k] = Node.prototype[k] = v;

  class CharacterData extends Node {
    get data() { return H.text(this.__id); } set data(v) { H.setText(this.__id, String(v)); }
    get length() { return this.data.length; }
    get nodeName() { return this.nodeType === 3 ? "#text" : "#comment"; }
    get wholeText() { return this.data; }
    substringData(o, n) { return this.data.substr(o, n); }
    appendData(s) { this.data += s; }
    remove() { H.detach(this.__id); }
    splitText(o) { const d = this.data; this.data = d.slice(0, o); const t = document.createTextNode(d.slice(o)); const p = this.parentNode; if (p) p.insertBefore(t, this.nextSibling); return t; }
  }
  class Text extends CharacterData {}
  class Comment extends CharacterData {}
  class DocumentType extends Node { get name() { return H.tag(this.__id); } get nodeName() { return this.name; } }

  const upper = (s) => s.toUpperCase();
  class ClassList {
    constructor(el) { this.el = el; }
    _a() { const v = this.el.getAttribute("class"); return v ? v.split(/\s+/).filter(Boolean) : []; }
    _s(a) { this.el.setAttribute("class", a.join(" ")); }
    get length() { return this._a().length; } get value() { return this.el.getAttribute("class") || ""; } set value(v) { this.el.setAttribute("class", v); }
    item(i) { return this._a()[i] || null; } contains(c) { return this._a().includes(c); }
    add(...c) { const a = this._a(); for (const x of c) if (!a.includes(x)) a.push(x); this._s(a); }
    remove(...c) { this._s(this._a().filter((x) => !c.includes(x))); }
    toggle(c, force) { const has = this.contains(c); if (force === undefined ? has : !force) { this.remove(c); return false; } this.add(c); return true; }
    replace(o, n) { const a = this._a(); const i = a.indexOf(o); if (i < 0) return false; a[i] = n; this._s([...new Set(a)]); return true; }
    toString() { return this.value; } [Symbol.iterator]() { return this._a()[Symbol.iterator](); } forEach(f) { this._a().forEach(f); }
  }
  const camelToKebab = (s) => s.replace(/[A-Z]/g, (m) => "-" + m.toLowerCase());
  class CSSStyleDeclaration {
    constructor(el) { Object.defineProperty(this, "__el", { value: el }); return new Proxy(this, { get: (t, k, r) => (typeof k === "symbol" || k in t ? Reflect.get(t, k, r) : t.getPropertyValue(camelToKebab(k))), set: (t, k, v) => { if (typeof k === "symbol" || k in t) return Reflect.set(t, k, v); t.setProperty(camelToKebab(k), v); return true; } }); }
    _m() { const m = new Map(); const s = this.__el.getAttribute("style") || ""; for (const part of s.split(";")) { const i = part.indexOf(":"); if (i > 0) m.set(part.slice(0, i).trim().toLowerCase(), part.slice(i + 1).trim()); } return m; }
    _w(m) { const s = [...m].map(([k, v]) => k + ": " + v).join("; "); if (s) this.__el.setAttribute("style", s + ";"); else this.__el.removeAttribute("style"); }
    getPropertyValue(n) { return this._m().get(String(n).toLowerCase()) || ""; }
    setProperty(n, v) { const m = this._m(); n = String(n).toLowerCase(); if (v == null || v === "") m.delete(n); else m.set(n, String(v)); this._w(m); }
    removeProperty(n) { const m = this._m(); n = String(n).toLowerCase(); const o = m.get(n) || ""; m.delete(n); this._w(m); return o; }
    get cssText() { return this.__el.getAttribute("style") || ""; } set cssText(v) { this.__el.setAttribute("style", String(v)); }
    get length() { return this._m().size; } item(i) { return [...this._m().keys()][i] || ""; }
  }
  const dataProxy = (el) => new Proxy({}, {
    get: (_, k) => { if (typeof k === "symbol") return undefined; const v = el.getAttribute("data-" + camelToKebab(k)); return v === null ? undefined : v; },
    set: (_, k, v) => { el.setAttribute("data-" + camelToKebab(k), String(v)); return true; },
    has: (_, k) => el.hasAttribute("data-" + camelToKebab(String(k))),
    deleteProperty: (_, k) => { el.removeAttribute("data-" + camelToKebab(String(k))); return true; },
    ownKeys: () => el.getAttributeNames().filter((n) => n.startsWith("data-")).map((n) => n.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase())),
    getOwnPropertyDescriptor: (_, k) => (el.hasAttribute("data-" + camelToKebab(String(k))) ? { enumerable: true, configurable: true, value: el.getAttribute("data-" + camelToKebab(String(k))) } : undefined),
  });
  const zeroRect = () => ({ x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0, toJSON() { return this; } });

  class Element extends Node {
    get nodeName() { const t = H.tag(this.__id); return H.isHtml(this.__id) ? upper(t) : t; }
    get tagName() { return this.nodeName; } get localName() { return H.tag(this.__id); }
    get namespaceURI() { return H.isHtml(this.__id) ? NS_HTML : NS_SVG; }
    getAttribute(n) { const v = H.getAttr(this.__id, n); return v === undefined ? null : v; }
    setAttribute(n, v) { H.setAttr(this.__id, String(n), String(v)); }
    setAttributeNS(_, n, v) { this.setAttribute(n, v); } getAttributeNS(_, n) { return this.getAttribute(n); }
    removeAttribute(n) { H.removeAttr(this.__id, n); } removeAttributeNS(_, n) { this.removeAttribute(n); }
    hasAttribute(n) { return H.getAttr(this.__id, n) !== undefined; } hasAttributes() { return H.attrNames(this.__id).length > 0; }
    getAttributeNames() { return H.attrNames(this.__id); }
    toggleAttribute(n, f) { const h = this.hasAttribute(n); if (f === undefined ? h : !f) { this.removeAttribute(n); return false; } if (!h) this.setAttribute(n, ""); return true; }
    get attributes() { return H.attrNames(this.__id).map((n) => ({ name: n, value: this.getAttribute(n), nodeName: n, nodeValue: this.getAttribute(n), specified: true })); }
    get id() { return this.getAttribute("id") || ""; } set id(v) { this.setAttribute("id", v); }
    get className() { return this.getAttribute("class") || ""; } set className(v) { this.setAttribute("class", v); }
    get classList() { return this.__cl || (this.__cl = new ClassList(this)); }
    get style() { return this.__st || (this.__st = new CSSStyleDeclaration(this)); } set style(v) { this.style.cssText = v; }
    get dataset() { return this.__ds || (this.__ds = dataProxy(this)); }
    get innerHTML() { return H.innerHTML(this.__id); } set innerHTML(v) { H.setInnerHTML(this.__id, String(v)); }
    get outerHTML() { return H.outerHTML(this.__id); }
    set outerHTML(v) { const p = this.parentNode; if (!p) return; const ids = H.parseFragment(String(v)); for (const k of ids) H.insertBefore(p.__id, k, this.__id); H.detach(this.__id); }
    get innerText() { return H.text(this.__id); } set innerText(v) { H.setText(this.__id, String(v)); }
    get children() { return H.children(this.__id).filter((c) => H.kind(c) === 1).map(wrap); }
    get childElementCount() { return this.children.length; }
    get firstElementChild() { return this.children[0] || null; } get lastElementChild() { const c = this.children; return c[c.length - 1] || null; }
    get nextElementSibling() { for (let n = this.nextSibling; n; n = n.nextSibling) if (n.nodeType === 1) return n; return null; }
    get previousElementSibling() { for (let n = this.previousSibling; n; n = n.previousSibling) if (n.nodeType === 1) return n; return null; }
    querySelectorAll(s) { return arr(H.qsa(this.__id, String(s))); }
    querySelector(s) { const r = H.qsa(this.__id, String(s)); return r.length ? wrap(r[0]) : null; }
    matches(s) { return H.matches(this.__id, String(s)); } webkitMatchesSelector(s) { return this.matches(s); } msMatchesSelector(s) { return this.matches(s); }
    closest(s) { for (let n = this; n && n.nodeType === 1; n = n.parentNode) if (n.matches(s)) return n; return null; }
    getElementsByTagName(t) { t = String(t).toLowerCase(); return t === "*" ? this.querySelectorAll("*") : arr(H.qsa(this.__id, t)); }
    getElementsByClassName(c) { return this.querySelectorAll("." + String(c).trim().split(/\s+/).join(".")); }
    insertAdjacentHTML(pos, html) { this._adj(pos, H.parseFragment(String(html)).map(wrap)); }
    insertAdjacentElement(pos, el) { this._adj(pos, [el]); return el; }
    insertAdjacentText(pos, t) { this._adj(pos, [document.createTextNode(t)]); }
    _adj(pos, nodes) {
      pos = String(pos).toLowerCase();
      const into = (p, ref) => { for (const n of nodes) p.insertBefore(n, ref); };
      if (pos === "beforeend") into(this, null); else if (pos === "afterbegin") into(this, this.firstChild);
      else if (pos === "beforebegin") into(this.parentNode, this); else if (pos === "afterend") into(this.parentNode, this.nextSibling);
    }
    _nodes(a) { return a.map((x) => (x instanceof Node ? x : document.createTextNode(String(x)))); }
    append(...a) { for (const n of this._nodes(a)) this.appendChild(n); } prepend(...a) { const f = this.firstChild; for (const n of this._nodes(a)) this.insertBefore(n, f); }
    before(...a) { const p = this.parentNode; if (p) for (const n of this._nodes(a)) p.insertBefore(n, this); }
    after(...a) { const p = this.parentNode; if (p) { const r = this.nextSibling; for (const n of this._nodes(a)) p.insertBefore(n, r); } }
    replaceWith(...a) { this.before(...a); this.remove(); } remove() { H.detach(this.__id); }
    replaceChildren(...a) { H.clear(this.__id); this.append(...a); }
    focus() { document.__active = this; } blur() { if (document.__active === this) document.__active = null; }
    click() { const e = new MouseEvent("click", { bubbles: true, cancelable: true, view: g }); return this.dispatchEvent(e); }
    scrollIntoView() {} scroll() {} scrollTo() {} scrollBy() {}
    getBoundingClientRect() { return zeroRect(); } getClientRects() { return []; }
    get offsetWidth() { return 0; } get offsetHeight() { return 0; } get offsetTop() { return 0; } get offsetLeft() { return 0; } get offsetParent() { return null; }
    get clientWidth() { return this === document.documentElement || this === document.body ? g.innerWidth : 0; } get clientHeight() { return this === document.documentElement || this === document.body ? g.innerHeight : 0; } get clientTop() { return 0; } get clientLeft() { return 0; }
    get scrollWidth() { return 0; } get scrollHeight() { return 0; }
    get scrollTop() { return this.__st_ || 0; } set scrollTop(v) { this.__st_ = +v; } get scrollLeft() { return this.__sl_ || 0; } set scrollLeft(v) { this.__sl_ = +v; }
    get hidden() { return this.hasAttribute("hidden"); } set hidden(v) { this.toggleAttribute("hidden", !!v); }
    get tabIndex() { const v = this.getAttribute("tabindex"); return v === null ? -1 : +v; } set tabIndex(v) { this.setAttribute("tabindex", v); }
    get isContentEditable() { return false; }
    attachShadow() { throw new DOMException("Shadow DOM is not supported", "NotSupportedError"); }
    animate() { return { cancel() {}, finish() {}, onfinish: null, finished: Promise.resolve() }; }
    getAnimations() { return []; }
    requestFullscreen() { return Promise.resolve(); }
    canPlayType() { return ""; } play() { return Promise.reject(new DOMException("No media support", "NotSupportedError")); } pause() {}
    // No media decoding: a load always fails, asynchronously, like an unsupported or missing file.
    load() { setTimeout(() => { const src = this.querySelectorAll("source"); if (src.length) src.forEach((x) => x.dispatchEvent(new Event("error"))); else this.dispatchEvent(new Event("error")); }, 0); }
    getContext() { return null; } toDataURL() { return "data:,"; }
  }
  const attrs = { title: "title", lang: "lang", dir: "dir", href: "href", src: "src", alt: "alt", rel: "rel", target: "target", name: "name", placeholder: "placeholder", htmlFor: "for", accept: "accept", action: "action", method: "method", media: "media", role: "role", content: "content", charset: "charset", width: "width", height: "height" };
  for (const [p, a] of Object.entries(attrs)) Object.defineProperty(Element.prototype, p, { configurable: true, get() { const v = this.getAttribute(a); return v === null ? "" : v; }, set(v) { this.setAttribute(a, v); } });
  const bools = { disabled: "disabled", readOnly: "readonly", required: "required", multiple: "multiple", autofocus: "autofocus", defaultChecked: "checked", defaultSelected: "selected", open: "open", async: "async", defer: "defer" };
  for (const [p, a] of Object.entries(bools)) Object.defineProperty(Element.prototype, p, { configurable: true, get() { return this.hasAttribute(a); }, set(v) { this.toggleAttribute(a, !!v); } });
  const state = (name, attr, dflt) => Object.defineProperty(Element.prototype, name, { configurable: true,
    get() { return this["__" + name] !== undefined ? this["__" + name] : dflt(this); }, set(v) { this["__" + name] = v; } });
  state("checked", "checked", (e) => e.hasAttribute("checked"));
  state("selected", "selected", (e) => e.hasAttribute("selected"));
  Object.defineProperty(Element.prototype, "type", { configurable: true, get() { const t = this.getAttribute("type"); const tag = H.tag(this.__id); if (tag === "input") return (t || "text").toLowerCase(); if (tag === "select") return this.multiple ? "select-multiple" : "select-one"; if (tag === "button") return (t || "submit").toLowerCase(); return t === null ? "" : t; }, set(v) { this.setAttribute("type", v); } });
  Object.defineProperty(Element.prototype, "value", { configurable: true,
    get() { if (this.__value !== undefined) return this.__value; const tag = H.tag(this.__id);
      if (tag === "textarea") return this.textContent;
      if (tag === "select") { const o = this.querySelectorAll("option"); const s = o.find((x) => x.selected) || o[0]; return s ? s.value : ""; }
      if (tag === "option") { const v = this.getAttribute("value"); return v === null ? this.textContent : v; }
      const v = this.getAttribute("value"); return v === null ? (this.type === "checkbox" || this.type === "radio" ? "on" : "") : v; },
    set(v) { this.__value = String(v); } });
  Object.defineProperty(Element.prototype, "selectedIndex", { configurable: true, get() { return this.querySelectorAll("option").findIndex((x) => x.selected); }, set(i) { this.querySelectorAll("option").forEach((o, k) => { o.selected = k === i; }); } });
  Object.defineProperty(Element.prototype, "text", { configurable: true, get() { return this.textContent; }, set(v) { this.textContent = v; } });
  Object.defineProperty(Element.prototype, "options", { configurable: true, get() { return this.querySelectorAll("option"); } });
  Object.defineProperty(Element.prototype, "form", { configurable: true, get() { return this.closest("form"); } });
  Object.defineProperty(Element.prototype, "sheet", { configurable: true, get() { return { cssRules: [], rules: [], insertRule() { return 0; }, deleteRule() {} }; } });
  Object.defineProperty(Element.prototype, "complete", { configurable: true, get() { return true; } });
  Object.defineProperty(Element.prototype, "naturalWidth", { configurable: true, get() { return 0; } });
  Object.defineProperty(Element.prototype, "naturalHeight", { configurable: true, get() { return 0; } });

  class Document extends Node {
    get nodeName() { return this.__id === 0 ? "#document" : "#document-fragment"; }
    get documentElement() { return this._first("html"); }
    _first(tag) { const r = H.qsa(this.__id, tag); return r.length ? wrap(r[0]) : null; }
    get head() { return this._first("head"); } get body() { return this._first("body"); }
    get doctype() { const c = H.children(this.__id).find((x) => H.kind(x) === 10); return c === undefined ? null : wrap(c); }
    get location() { return g.location; } set location(v) {}
    get defaultView() { return g; } get URL() { return g.location.href; } get documentURI() { return g.location.href; } get baseURI() { return g.location.href; }
    get readyState() { return g.__ready; } get characterSet() { return "UTF-8"; } get contentType() { return "text/html"; } get compatMode() { return "CSS1Compat"; }
    get hidden() { return false; } get visibilityState() { return "visible"; } hasFocus() { return true; }
    get activeElement() { return this.__active || this.body; }
    get title() { const t = this._first("title"); return t ? t.textContent : ""; } set title(v) { let t = this._first("title"); if (!t) { t = this.createElement("title"); this.head.appendChild(t); } t.textContent = v; }
    get cookie() { return g.__cookie || ""; } set cookie(v) { g.__cookie = String(v).split(";")[0]; }
    get currentScript() { return g.__cur >= 0 ? wrap(g.__cur) : null; }
    get styleSheets() { return []; } get fonts() { return { ready: Promise.resolve(), load: () => Promise.resolve([]), check: () => true, add() {}, forEach() {}, addEventListener() {} }; }
    get scrollingElement() { return this.documentElement; } get forms() { return this.querySelectorAll("form"); } get images() { return this.querySelectorAll("img"); } get links() { return this.querySelectorAll("a[href]"); } get scripts() { return this.querySelectorAll("script"); }
    get implementation() { return { createHTMLDocument: (t) => { const d = wrap(H.createDocument()); if (t) d.title = t; return d; }, createDocument: () => wrap(H.createDocument()), hasFeature: () => true }; }
    createElement(t) { return wrap(H.createElement(String(t))); } createElementNS(ns, t) { return wrap(H.createElement(String(t), ns === NS_SVG ? "svg" : undefined)); }
    createTextNode(s) { return wrap(H.createText(String(s))); } createComment(s) { return wrap(H.createComment(String(s))); }
    createDocumentFragment() { return wrap(H.createFragment()); }
    createEvent(t) { const k = /mouse/i.test(t) ? MouseEvent : /key/i.test(t) ? KeyboardEvent : /custom/i.test(t) ? CustomEvent : Event; return new k(""); }
    createRange() { return { setStart() {}, setEnd() {}, selectNodeContents() {}, collapse() {}, getBoundingClientRect: zeroRect, getClientRects: () => [], createContextualFragment: (h) => { const f = document.createDocumentFragment(); for (const k of H.parseFragment(h)) f.appendChild(wrap(k)); return f; }, commonAncestorContainer: null, startContainer: null, endContainer: null }; }
    createTreeWalker() { throw new DOMException("TreeWalker is not supported", "NotSupportedError"); }
    getElementById(id) { id = String(id); const r = H.qsa(this.__id, "#" + CSSescape(id)); return r.length ? wrap(r[0]) : null; }
    getElementsByName(n) { return this.querySelectorAll("[name=\"" + n + "\"]"); }
    getSelection() { return { rangeCount: 0, removeAllRanges() {}, addRange() {}, toString: () => "", isCollapsed: true }; }
    elementFromPoint() { return null; } elementsFromPoint() { return []; }
    addEventListener(...a) { super.addEventListener(...a); } execCommand() { return false; }
    adoptNode(n) { return n; } importNode(n, d) { return n.cloneNode(!!d); }
    querySelectorAll(s) { return arr(H.qsa(this.__id, String(s))); } querySelector(s) { const r = H.qsa(this.__id, String(s)); return r.length ? wrap(r[0]) : null; }
    getElementsByTagName(t) { t = String(t).toLowerCase(); return arr(H.qsa(this.__id, t === "*" ? "*" : t)); }
    getElementsByClassName(c) { return this.querySelectorAll("." + String(c).trim().split(/\s+/).join(".")); }
    append(...a) { for (const x of a) this.appendChild(x instanceof Node ? x : document.createTextNode(String(x))); } prepend(...a) { const f = this.firstChild; for (const x of a) this.insertBefore(x, f); }
    replaceChildren(...a) { H.clear(this.__id); this.append(...a); }
    get firstElementChild() { return this.children[0] || null; } get lastElementChild() { const c = this.children; return c[c.length - 1] || null; }
    get children() { return H.children(this.__id).filter((c) => H.kind(c) === 1).map(wrap); } get childElementCount() { return this.children.length; }
    open() {} close() {} write() {} writeln() {}
  }
  const CSSescape = (s) => String(s).replace(/[^\w -￿-]/g, (c) => "\\" + c).replace(/^(-?)(\d)/, (_, d, n) => d + "\\3" + n + " ");
  g.CSS = { escape: CSSescape, supports: () => false };
  class DocumentFragment extends Document {}
  class DOMException extends Error { constructor(m, n) { super(m); this.name = n || "Error"; this.code = 0; } }

  function wrap(id) {
    let w = wrappers.get(id); if (w) return w;
    switch (H.kind(id)) {
      case 1: w = new Element(id); break; case 3: w = new Text(id); break; case 8: w = new Comment(id); break;
      case 9: w = new Document(id); break; case 11: w = new DocumentFragment(id); break; default: w = new DocumentType(id);
    }
    wrappers.set(id, w); return w;
  }

  // ---- window globals ---------------------------------------------------------------------
  Object.assign(g, { Event, UIEvent, MouseEvent, KeyboardEvent, CustomEvent, FocusEvent, InputEvent, TouchEvent, PointerEvent, WheelEvent, HashChangeEvent, PopStateEvent, StorageEvent, ProgressEvent,
    EventTarget, Node, CharacterData, Text, Comment, Element, HTMLElement: Element, SVGElement: Element, Document, HTMLDocument: Document, DocumentFragment, DocumentType, DOMException });
  for (const n of ["HTMLInputElement", "HTMLSelectElement", "HTMLTextAreaElement", "HTMLButtonElement", "HTMLAnchorElement", "HTMLImageElement", "HTMLFormElement", "HTMLOptionElement", "HTMLCanvasElement", "HTMLMediaElement", "HTMLAudioElement", "HTMLVideoElement", "HTMLDivElement", "HTMLSpanElement", "HTMLStyleElement", "HTMLScriptElement", "HTMLBodyElement", "HTMLHtmlElement", "HTMLTemplateElement"]) g[n] = class extends Element {};
  g.NodeList = Array; g.HTMLCollection = Array;
  g.window = g.self = g.top = g.parent = g.frames = g; g.globalThis = g;
  g.document = wrap(0);
  g.__cur = -1; g.__ready = "loading";
  g.Window = function Window() {};
  Object.setPrototypeOf(g, EventTarget.prototype);
  g.name = ""; g.closed = false; g.length = 0; g.opener = null; g.origin = "null";
  g.innerWidth = 1280; g.innerHeight = 720; g.outerWidth = 1280; g.outerHeight = 720; g.devicePixelRatio = 1;
  g.screenX = g.screenY = g.scrollX = g.scrollY = g.pageXOffset = g.pageYOffset = 0; g.isSecureContext = false;
  g.screen = { width: 1280, height: 720, availWidth: 1280, availHeight: 720, colorDepth: 24, pixelDepth: 24, orientation: { type: "landscape-primary", angle: 0, addEventListener() {} } };
  g.navigator = { userAgent: "Mozilla/5.0 (Linux; Android 14) Weblo/0.1 Vexlo", appName: "Netscape", appVersion: "5.0", platform: "Linux", vendor: "", language: "en-US", languages: ["en-US", "en"], onLine: true, cookieEnabled: false, maxTouchPoints: 5, hardwareConcurrency: 4, doNotTrack: null,
    clipboard: { writeText: () => Promise.resolve(), readText: () => Promise.resolve("") }, serviceWorker: undefined, vibrate: () => false, userAgentData: undefined, mediaDevices: undefined, getGamepads: () => [], sendBeacon: () => true };
  const loc = { href: "about:blank", protocol: "file:", host: "", hostname: "", port: "", pathname: "/", search: "", hash: "", origin: "null", assign() {}, replace() {}, reload() {}, toString() { return this.href; } };
  g.location = loc;
  g.history = { length: 1, state: null, scrollRestoration: "auto", pushState(s) { this.state = s; }, replaceState(s) { this.state = s; }, back() {}, forward() {}, go() {} };
  g.performance = { now: () => g.__now, timeOrigin: 0, mark() {}, measure() {}, getEntriesByName: () => [], getEntriesByType: () => [], timing: {} };
  g.getComputedStyle = (el) => { const s = new CSSStyleDeclaration(el); return new Proxy(s, { get(t, k, r) { if (k === "getPropertyValue") return (n) => t.getPropertyValue(n) || (n === "display" ? (el.style.display || "block") : ""); if (typeof k === "string" && !(k in t)) { const v = t.getPropertyValue(camelToKebab(k)); return v || (k === "display" ? "block" : ""); } return Reflect.get(t, k, r); } }); };
  g.matchMedia = (q) => ({ matches: false, media: String(q), onchange: null, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, dispatchEvent() { return true; } });
  g.MutationObserver = class { constructor(f) { this.f = f; } observe() {} disconnect() {} takeRecords() { return []; } };
  g.ResizeObserver = g.IntersectionObserver = class { constructor() {} observe() {} unobserve() {} disconnect() {} };
  g.scrollTo = g.scroll = g.scrollBy = g.focus = g.blur = g.alert = g.print = g.close = g.stop = () => {};
  g.confirm = () => false; g.prompt = () => null; g.open = () => null; g.getSelection = () => document.getSelection();
  g.CSSStyleDeclaration = CSSStyleDeclaration;
  g.DOMParser = class { parseFromString(s) { const d = wrap(H.createDocument()); const b = d.body; for (const k of H.parseFragment(String(s))) b.appendChild(wrap(k)); return d; } };
  g.XMLSerializer = class { serializeToString(n) { return n.outerHTML !== undefined ? n.outerHTML : H.outerHTML(n.__id); } };
  g.Image = function (w, h) { const e = document.createElement("img"); if (w) e.setAttribute("width", w); if (h) e.setAttribute("height", h); return e; };
  g.Audio = function (src) { const e = document.createElement("audio"); if (src) e.src = src; e.play = () => Promise.resolve(); e.pause = () => {}; e.load = () => {}; return e; };
  g.XMLHttpRequest = class { constructor() { this.readyState = 0; this.status = 0; } open() { this.readyState = 1; } setRequestHeader() {} overrideMimeType() {} send() { this.status = 0; setTimeout(() => { this.readyState = 4; this.onerror && this.onerror({ type: "error" }); this.onloadend && this.onloadend({}); }, 0); } abort() {} addEventListener(t, f) { this["on" + t] = f; } };
  g.XMLHttpRequest.DONE = 4;
  g.fetch = () => Promise.reject(new TypeError("fetch: no network in Weblo"));
  g.Blob = class { constructor(p, o) { this.parts = p || []; this.type = (o && o.type) || ""; this.size = this.parts.reduce((n, x) => n + (x.length || 0), 0); } };
  g.URL = class URL { constructor(u) { this.href = String(u); } static createObjectURL() { return "blob:weblo"; } static revokeObjectURL() {} toString() { return this.href; } };
  g.URLSearchParams = class { constructor(s) { this.m = []; String(s || "").replace(/^\?/, "").split("&").filter(Boolean).forEach((p) => { const [k, v] = p.split("="); this.m.push([decodeURIComponent(k), decodeURIComponent(v || "")]); }); } get(k) { const e = this.m.find((x) => x[0] === k); return e ? e[1] : null; } has(k) { return this.m.some((x) => x[0] === k); } };
  g.FileReader = class { readAsDataURL() {} readAsText() {} };
  g.File = g.Blob; g.FormData = class { constructor() { this.m = []; } append(k, v) { this.m.push([k, v]); } };
  g.AbortController = class { constructor() { this.signal = { aborted: false, addEventListener() {} }; } abort() { this.signal.aborted = true; } };
  g.TextEncoder = g.TextEncoder || class { encode(s) { const o = []; for (const c of unescape(encodeURIComponent(s))) o.push(c.charCodeAt(0)); return new Uint8Array(o); } };
  g.TextDecoder = g.TextDecoder || class { decode(b) { let s = ""; for (const x of b) s += String.fromCharCode(x); try { return decodeURIComponent(escape(s)); } catch (e) { return s; } } };
  g.btoa = g.btoa || ((s) => { const c = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"; let o = "", i = 0; s = String(s); while (i < s.length) { const a = s.charCodeAt(i++), b = s.charCodeAt(i++), d = s.charCodeAt(i++); o += c[a >> 2] + c[((a & 3) << 4) | (b >> 4 || 0)] + (isNaN(b) ? "=" : c[((b & 15) << 2) | (d >> 6 || 0)]) + (isNaN(d) ? "=" : c[d & 63]); } return o; });
  g.atob = g.atob || ((s) => { const c = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"; s = String(s).replace(/=+$/, ""); let o = "", bits = 0, n = 0; for (const ch of s) { bits = (bits << 6) | c.indexOf(ch); n += 6; if (n >= 8) { n -= 8; o += String.fromCharCode((bits >> n) & 255); } } return o; });
  g.structuredClone = g.structuredClone || ((v) => JSON.parse(JSON.stringify(v)));
  g.queueMicrotask = g.queueMicrotask || ((f) => Promise.resolve().then(f));

  // console
  const fmt = (a) => a.map((x) => { if (typeof x === "string") return x; try { return x instanceof Error ? x.stack || String(x) : JSON.stringify(x); } catch (e) { return String(x); } }).join(" ");
  g.console = { log: (...a) => H.log("log", fmt(a)), info: (...a) => H.log("info", fmt(a)), warn: (...a) => H.log("warn", fmt(a)), error: (...a) => H.log("error", fmt(a)), debug() {}, trace() {}, dir() {}, group() {}, groupEnd() {}, groupCollapsed() {}, time() {}, timeEnd() {}, table() {}, assert() {}, clear() {}, count() {} };

  // QuickJS ships without Intl; supply the tiny subset page scripts tend to touch.
  if (typeof g.Intl === "undefined") {
    class Dummy { constructor(l, o) { this.o = o || {}; } format(v) { return String(v); } resolvedOptions() { return { locale: "en-US" }; } formatToParts(v) { return [{ type: "literal", value: String(v) }]; } }
    g.Intl = { DateTimeFormat: Dummy, NumberFormat: Dummy, Collator: class { compare(a, b) { return a < b ? -1 : a > b ? 1 : 0; } }, PluralRules: class { select(n) { return n === 1 ? "one" : "other"; } }, Segmenter: class { segment(s) { return Array.from(s).map((c, i) => ({ segment: c, index: i })); } } };
  }

  // storage
  let lastMap = null;
  class Storage { constructor() { Object.defineProperty(this, "__m", { value: (lastMap = new Map()) }); return new Proxy(this, {
      get: (t, k, r) => (typeof k === "symbol" || k === "__m" || k in Storage.prototype ? Reflect.get(t, k, r) : (t.__m.has(k) ? t.__m.get(k) : undefined)),
      set: (t, k, v) => { t.__m.set(String(k), String(v)); return true; }, deleteProperty: (t, k) => { t.__m.delete(k); return true; },
      has: (t, k) => t.__m.has(k) || k in Storage.prototype, ownKeys: (t) => [...t.__m.keys()], getOwnPropertyDescriptor: (t, k) => (t.__m.has(k) ? { enumerable: true, configurable: true, value: t.__m.get(k) } : undefined) }); }
    get length() { return this.__m.size; } key(i) { return [...this.__m.keys()][i] ?? null; } getItem(k) { return this.__m.has(String(k)) ? this.__m.get(String(k)) : null; }
    setItem(k, v) { this.__m.set(String(k), String(v)); } removeItem(k) { this.__m.delete(String(k)); } clear() { this.__m.clear(); } }
  g.Storage = Storage; g.localStorage = new Storage(); const lsMap = lastMap; g.sessionStorage = new Storage();
  // Persistence hooks: the host loads a JSON object into localStorage at boot and polls __storeTake() for changes.
  { const m = lsMap; let dirty = false;
    const mark = () => { dirty = true; };
    for (const k of ["set", "delete", "clear"]) { const f = m[k].bind(m); m[k] = (...a) => { const r = f(...a); mark(); return r; }; }
    g.__storeLoad = (json) => { try { const o = JSON.parse(json); if (o && typeof o === "object") { for (const k of Object.keys(o)) if (typeof o[k] === "string") Map.prototype.set.call(m, k, o[k]); } } catch (e) { H.log("error", "storage load: " + e); } dirty = false; };
    g.__storeTake = () => { if (!dirty) return null; dirty = false; const o = {}; for (const [k, v] of m) o[k] = v; return JSON.stringify(o); }; }

  // ---- timers (virtual time; Rust drives __advance) ------------------------------------
  let now = 0, seq = 1; const timers = new Map(); g.__now = 0;
  g.setTimeout = (f, ms, ...a) => { const id = seq++; timers.set(id, { at: now + Math.max(0, +ms || 0), f, a, every: 0, n: id }); return id; };
  g.setInterval = (f, ms, ...a) => { const id = seq++; const e = Math.max(1, +ms || 0); timers.set(id, { at: now + e, f, a, every: e, n: id }); return id; };
  g.clearTimeout = g.clearInterval = (id) => { timers.delete(id); };
  g.setImmediate = (f, ...a) => g.setTimeout(f, 0, ...a);
  g.requestAnimationFrame = (f) => g.setTimeout(() => f(g.performance.now()), 16); g.cancelAnimationFrame = g.clearTimeout;
  g.requestIdleCallback = (f) => g.setTimeout(() => f({ timeRemaining: () => 10, didTimeout: false }), 1); g.cancelIdleCallback = g.clearTimeout;
  g.__advance = (ms) => {
    const end = now + ms;
    for (let guard = 0; guard < 100000; guard++) {
      let best = null; for (const t of timers.values()) if (t.at <= end && (!best || t.at < best.at || (t.at === best.at && t.n < best.n))) best = t;
      if (!best) break;
      now = Math.max(now, best.at); g.__now = now;
      if (best.every) { best.at = now + best.every; } else timers.delete(best.n);
      try { typeof best.f === "function" ? best.f(...best.a) : (0, eval)(String(best.f)); } catch (e) { H.log("error", "timer: " + (e && e.stack || e)); }
    }
    now = end; g.__now = now;
  };
  g.__resize = (w, h) => {
    if (w === g.innerWidth && h === g.innerHeight) return;
    g.innerWidth = g.outerWidth = w; g.innerHeight = g.outerHeight = h; g.screen.width = g.screen.availWidth = w; g.screen.height = g.screen.availHeight = h;
    g.dispatchEvent(new Event("resize"));
  };
  g.__click = (id) => wrap(id).click();
  g.__wrap = wrap;
  g.__boot_done = () => {
    g.__cur = -1; g.__ready = "interactive";
    document.dispatchEvent(new Event("readystatechange"));
    document.dispatchEvent(new Event("DOMContentLoaded", { bubbles: true }));
    // Like a browser, "complete" and `load` come in a later task, after DOMContentLoaded handlers
    // (jQuery's `ready` callbacks run asynchronously and may register `readystatechange` listeners).
    g.setTimeout(() => {
      g.__ready = "complete";
      document.dispatchEvent(new Event("readystatechange"));
      g.dispatchEvent(new Event("load"));
    }, 1);
  };
})(globalThis);
