// OpenLens: filters that apply themselves (#1028 B4, D-136, D-164). No
// dependency, no inline code. A filter form marked `data-autosubmit` is a
// plain GET form with an Apply button, which is all a page without script
// shows. This file submits it when a select, a radio or a checkbox is
// picked, and hides Apply when no field of the form needs typing.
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
  var TYPED = "textarea, input:not([type=hidden]):not([type=radio]):not([type=checkbox])";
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
    if (!f.querySelector(TYPED) && !isOpen(f.closest("[popover]"))) show(false);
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
})();
