// OpenLens: filters that apply themselves (#1028 B4, D-136, D-164). No
// dependency, no inline code. A filter form marked `data-autosubmit` is a
// plain GET form with an Apply button, which is all a page without script
// shows. This file submits it when a select, a radio or a checkbox is
// picked, and hides Apply, except beside a date, which is typed whole.
//
// A text or a number applies soon after the last key (D-450): the page of the
// form's address opens, and the field takes back its focus, its caret, what
// was typed meanwhile and its place on the screen. That is handed over in
// `sessionStorage`, in this tab, and removed as soon as it is read. The whole
// search is one entry in the history, so Back undoes it. A field marked
// `data-enter` holds a whole name and waits for Enter. So does every text on a
// touch screen, where the keyboard would close at each page.
//
// Keyboard (WCAG 3.2.2, On Input): arrow keys and type-ahead change a
// closed select or a radio group at once, so a change that follows such a
// key never submits; it reveals Apply instead. A pointer pick or Space
// submits. A select also submits on Enter, and on blur when its value
// moved since it took focus.
//
// A slow page is sent before its content (D-371): the lists of its filter bar
// hold the value in use alone, and the whole bar follows in a <template>.
// This file runs once all of it is there. It completes the lists of a filter
// that is open where they are, and the rest of that filter when it closes, so
// nothing moves under the reader and the focus stays.
(function () {
  "use strict";
  var PICK = "select, input[type=radio], input[type=checkbox]";
  var LIVE = "input[type=search], input[type=text], input[type=number]";
  var WHOLE = "textarea, input[type=date], input[type=datetime-local], input[type=time]";
  var DELAY = 400, KEY = "ol-typing";
  var touch = matchMedia("(pointer: coarse)");
  var wait, moving = null, again = false;
  function hand() {
    if (!moving) return;
    var x = moving.field, to = { path: location.pathname, action: x.form.getAttribute("action"), name: x.name,
      value: x.value, sent: moving.sent, from: x.selectionStart, till: x.selectionEnd, y: scrollY, at: Date.now() };
    try { sessionStorage.setItem(KEY, JSON.stringify(to)); } catch (e) { /* the page opens without it */ }
  }
  // Open the address of the form of `x`, without what is empty.
  function open(x) {
    if (!x.form.reportValidity()) return;
    var u = new URL(x.form.action), q = new URLSearchParams();
    new FormData(x.form).forEach(function (v, k) { if (v !== "") q.append(k, v); });
    u.search = q;
    // Whoever left the field since keeps the focus where it is.
    moving = document.activeElement === x ? { field: x, sent: x.value } : null;
    hand();
    if (again) location.replace(u);
    else location.assign(u);
  }
  function typing(x) {
    clearTimeout(wait);
    wait = setTimeout(open, DELAY, x);
  }
  // The field that was typed in on the page before this one.
  function resume() {
    var was = null;
    try {
      was = JSON.parse(sessionStorage.getItem(KEY));
      sessionStorage.removeItem(KEY);
    } catch (e) { return; }
    if (!was || was.path !== location.pathname || Date.now() - was.at > 60000) return;
    // The last one: a page sent in two times holds a hidden copy before it.
    var x = Array.from(document.querySelectorAll("form[data-autosubmit] input")).filter(function (i) {
      return i.name === was.name && i.type !== "hidden" && i.form.getAttribute("action") === was.action;
    }).pop();
    if (!x) return;
    for (var d = x.closest("details"); d; d = d.parentNode.closest("details")) d.open = true;
    x.value = was.value;
    scrollTo({ top: was.y, behavior: "instant" });
    x.focus({ preventScroll: true });
    try { x.setSelectionRange(was.from, was.till); } catch (e) { /* a number has no caret to set */ }
    again = true;
    // The search ends with its field: the next one is another entry.
    x.addEventListener("blur", function () { again = false; }, { once: true });
    if (was.value !== was.sent) typing(x);
  }
  function isOpen(pop) {
    try { return !!pop && pop.matches(":popover-open"); } catch (e) { return false; }
  }
  function enhance(f) {
    var apply = f.querySelectorAll("button[type=submit]");
    var nav = false; // the last input was a key that moves, not one that picks
    var start = null; // a focused select's value when it took focus
    var sent = false; // one submit per pick, freed for a page kept in history
    function go() {
      if (sent) return;
      sent = true;
      setTimeout(function () { sent = false; }, 1000);
      if (f.requestSubmit) f.requestSubmit();
      else f.submit();
    }
    function show(on) { apply.forEach(function (b) { b.hidden = !on; }); }
    // In a menu that closes, a text keeps its button.
    var texts = Array.from(f.querySelectorAll(LIVE)), live = f.closest("[popover]") || touch.matches ? [] :
      texts.filter(function (x) { return !x.hasAttribute("data-enter"); });
    if (live.length === texts.length && !f.querySelector(WHOLE) && !isOpen(f.closest("[popover]"))) show(false);
    live.forEach(function (x) {
      // Back shows what the server searched, not what was typed since.
      x.autocomplete = "off";
      x.addEventListener("input", function (e) { if (!e.isComposing) typing(x); });
      x.addEventListener("compositionstart", function () { clearTimeout(wait); });
      x.addEventListener("compositionend", function () { typing(x); });
      x.addEventListener("blur", function () {
        moving = null;
        try { sessionStorage.removeItem(KEY); } catch (e) { /* nothing was kept */ }
      });
      x.addEventListener("keydown", function (e) {
        if (e.key === "Enter" && !e.isComposing) moving = { field: x, sent: x.value };
      });
    });
    f.addEventListener("pointerdown", function () { nav = false; });
    f.addEventListener("mousedown", function () { nav = false; });
    f.addEventListener("keydown", function (e) {
      var k = e.key;
      nav = k !== " " && k !== "Enter" && k !== "Tab";
      if (k === "Enter" && e.target.matches("select")) setTimeout(go, 0);
    });
    f.addEventListener("focusin", function (e) {
      if (e.target.matches("select")) start = e.target.value;
    });
    f.addEventListener("focusout", function (e) {
      var t = e.target;
      if (t.matches("select") && start !== null && t.value !== start) go();
      start = null;
    });
    f.addEventListener("change", function (e) {
      if (!e.target.matches(PICK)) return;
      if (nav) return show(true);
      if (e.target.matches("select")) start = e.target.value;
      go();
    });
  }
  function complete(whole) {
    var pop = document.getElementById(whole.id);
    if (!pop) return;
    function swap() { pop.replaceChildren.apply(pop, Array.from(whole.childNodes)); }
    if (!isOpen(pop)) return swap();
    whole.querySelectorAll("select").forEach(function (all) {
      var list = pop.querySelector("select[name=" + all.name + "]");
      if (!list) return;
      var has = Array.from(list.options, function (o) { return o.value; });
      Array.from(all.options).forEach(function (o) {
        if (has.indexOf(o.value) < 0) list.add(o.cloneNode(true));
      });
    });
    pop.addEventListener("toggle", function closed() {
      if (isOpen(pop)) return;
      pop.removeEventListener("toggle", closed);
      swap();
      pop.querySelectorAll("form[data-autosubmit]").forEach(enhance);
    });
  }
  var full = document.getElementById("filters-full");
  if (full) full.content.querySelectorAll("[popover]").forEach(complete);
  document.querySelectorAll("form[data-autosubmit]").forEach(enhance);
  resume();
  // Whoever goes elsewhere does not go to the search.
  document.addEventListener("submit", function () { clearTimeout(wait); });
  document.addEventListener("click", function (e) {
    if (e.target.closest("a[href]") && !e.ctrlKey && !e.metaKey && !e.shiftKey) clearTimeout(wait);
  });
  addEventListener("pagehide", hand);
  // A page kept in memory comes back as the server sent it.
  addEventListener("pageshow", function (e) {
    if (!e.persisted) return;
    moving = null;
    document.querySelectorAll("form[data-autosubmit]").forEach(function (f) { f.reset(); });
  });
})();
