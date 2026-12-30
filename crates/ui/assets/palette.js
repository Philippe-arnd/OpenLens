// OpenLens: the Ctrl K / ⌘K palette (#1028 B3, #1306, D-136, D-164). No
// dependency, no inline code, no data of its own. The palette is a native
// popover holding a form and the lines the server rendered, in two groups;
// the phone's Search button opens it without any script. This file adds the
// shortcut, filtering as you type and the arrow keys. The first line that
// matches is ready for Enter; with none, the form looks the name up
// (features and people).
(function () {
  "use strict";
  var pal = document.getElementById("palette");
  if (!pal || !HTMLElement.prototype.hasOwnProperty("popover")) return;
  var q = document.getElementById("palette-q");
  var list = document.getElementById("palette-list");
  var none = document.getElementById("palette-none");
  var groups = [].slice.call(list.querySelectorAll(".palette-group"));
  var links = [].slice.call(list.querySelectorAll("a"));
  var shown = links, at = -1;
  // What finds a line: its name and the other words for it; then, when no
  // name matches, where it is too ("people" and the pages of People).
  var names = links.map(function (a) {
    return fold(a.querySelector(".label").textContent + " " + (a.dataset.words || ""));
  });
  var wide = links.map(function (a, i) { return names[i] + " " + fold(a.querySelector("small").textContent); });
  q.setAttribute("role", "combobox");
  q.setAttribute("aria-controls", list.id);
  q.setAttribute("aria-autocomplete", "list");
  q.setAttribute("aria-expanded", "true");
  list.setAttribute("role", "listbox");
  list.querySelectorAll("ul, li").forEach(function (x) { x.setAttribute("role", "none"); });
  links.forEach(function (a, i) {
    a.id = "palette-" + i;
    a.tabIndex = -1;
    a.setAttribute("role", "option");
  });
  // Rendered hidden: they only say the truth with this file.
  var mac = /Mac|iPhone|iPad/.test(navigator.platform || "");
  document.querySelectorAll(".kbd-hint, .palette-help").forEach(function (k) {
    if (mac && k.tagName === "KBD") k.textContent = "⌘K";
    k.hidden = false;
  });
  function fold(s) {
    return s.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
  }
  function pick(i) {
    if (shown[at]) shown[at].removeAttribute("aria-selected");
    at = i < shown.length ? i : -1;
    var a = shown[at];
    if (a) {
      a.setAttribute("aria-selected", "true");
      q.setAttribute("aria-activedescendant", a.id);
      a.scrollIntoView({ block: "nearest" });
    } else {
      q.removeAttribute("aria-activedescendant");
    }
  }
  function filter() {
    var words = fold(q.value).split(/\s+/).filter(Boolean);
    function having(texts) {
      return links.filter(function (a, i) {
        return words.every(function (w) { return texts[i].indexOf(w) >= 0; });
      });
    }
    pick(-1);
    shown = having(names);
    if (!shown.length) shown = having(wide);
    links.forEach(function (a) { a.parentNode.hidden = shown.indexOf(a) < 0; });
    groups.forEach(function (g) { g.hidden = !g.querySelector("li:not([hidden])"); });
    none.hidden = shown.length > 0;
    pick(0);
    if (at === 0) list.scrollTop = 0;
  }
  // An action whose dialog is on this page opens it here: following the
  // same `#id` again would not reload the page.
  function go(a) {
    var d = a.pathname === location.pathname && a.hash.length > 1 && document.getElementById(a.hash.slice(1));
    pal.hidePopover();
    if (d && d.matches("dialog.action-dialog")) {
      if (!d.open) d.showPopover();
    } else {
      location.assign(a.href);
    }
  }
  function plain(e) {
    return !(e.ctrlKey || e.metaKey || e.shiftKey || e.altKey);
  }
  list.addEventListener("click", function (e) {
    var a = e.target.closest("a");
    if (a && plain(e)) {
      e.preventDefault();
      go(a);
    }
  });
  function open() {
    q.value = "";
    pal.showPopover();
    // Now, not at the "toggle" event, which comes later: the first letters of
    // a fast typist would be lost.
    q.focus();
  }
  pal.addEventListener("toggle", function (e) {
    if (e.newState === "open") {
      filter();
      q.focus();
    }
  });
  q.addEventListener("input", filter);
  q.addEventListener("keydown", function (e) {
    var n = shown.length;
    if (e.key === "ArrowDown" && n) {
      e.preventDefault();
      pick(at + 1 < n ? at + 1 : 0);
    } else if (e.key === "ArrowUp" && n) {
      e.preventDefault();
      pick(at > 0 ? at - 1 : n - 1);
    } else if (e.key === "Enter" && !e.isComposing && shown[at]) {
      e.preventDefault();
      go(shown[at]);
    }
  });
  document.addEventListener("keydown", function (e) {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.key === "k" || e.key === "K")) {
      e.preventDefault();
      if (pal.matches(":popover-open")) pal.hidePopover();
      else open();
    }
  });
  // The sidebar's Search link opens the palette in place of its page.
  document.querySelectorAll(".search-link").forEach(function (s) {
    s.addEventListener("click", function (e) {
      if (plain(e)) {
        e.preventDefault();
        open();
      }
    });
  });
})();
