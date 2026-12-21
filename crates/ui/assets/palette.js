// OpenLens: the Ctrl K / ⌘K palette (#1028 B3, D-136, D-164). No
// dependency, no inline code, no data of its own. The palette is a native
// popover holding the Go to… form and the links the server rendered (pages
// and actions); the phone's Search button opens it without any script. This
// file adds the shortcut, filtering on the names as you type and the arrow
// keys. Enter opens a link picked with the arrows, or the only one left;
// otherwise the form looks the name up (features and people too).
(function () {
  "use strict";
  var pal = document.getElementById("palette");
  if (!pal || !HTMLElement.prototype.hasOwnProperty("popover")) return;
  var q = document.getElementById("palette-q");
  var list = document.getElementById("palette-list");
  var links = [].slice.call(list.querySelectorAll("a"));
  var shown = links, at = -1, moved = false;
  // The name only: the "Page" or "Action" after it is not matched.
  var names = links.map(function (a) { return fold(a.firstChild ? a.firstChild.textContent : ""); });
  q.setAttribute("role", "combobox");
  q.setAttribute("aria-controls", list.id);
  q.setAttribute("aria-autocomplete", "list");
  q.setAttribute("aria-expanded", "true");
  list.setAttribute("role", "listbox");
  links.forEach(function (a, i) {
    a.id = "palette-" + i;
    a.tabIndex = -1;
    a.setAttribute("role", "option");
    a.parentNode.setAttribute("role", "none");
  });
  // The shortcut hint is rendered hidden: it only says the truth with this file.
  var mac = /Mac|iPhone|iPad/.test(navigator.platform || "");
  document.querySelectorAll(".kbd-hint").forEach(function (k) {
    if (mac) k.textContent = "⌘K";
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
    pick(-1);
    moved = false;
    shown = links.filter(function (a, i) {
      var ok = words.every(function (w) { return names[i].indexOf(w) >= 0; });
      a.parentNode.hidden = !ok;
      return ok;
    });
    pick(words.length && shown.length === 1 ? 0 : -1);
  }
  // An action whose dialog is on this page opens it here: following the
  // same `#id` again would not reload the page.
  function go(a) {
    var d = a.pathname === location.pathname && a.hash.length > 1 && document.getElementById(a.hash.slice(1));
    if (d && d.matches("dialog.action-dialog")) {
      pal.hidePopover();
      if (!d.open) d.showPopover();
    } else {
      location.assign(a.href);
    }
  }
  list.addEventListener("click", function (e) {
    var a = e.target.closest("a");
    if (a && !(e.ctrlKey || e.metaKey || e.shiftKey)) {
      e.preventDefault();
      go(a);
    }
  });
  function open(text) {
    q.value = text;
    if (pal.matches(":popover-open")) {
      filter();
      q.focus();
    } else {
      pal.showPopover();
    }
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
      moved = true;
      pick(at + 1 < n ? at + 1 : 0);
    } else if (e.key === "ArrowUp" && n) {
      e.preventDefault();
      moved = true;
      pick(at > 0 ? at - 1 : n - 1);
    } else if (e.key === "Enter" && shown[at] && (moved || n === 1)) {
      e.preventDefault();
      go(shown[at]);
    }
  });
  document.addEventListener("keydown", function (e) {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.key === "k" || e.key === "K")) {
      e.preventDefault();
      if (pal.matches(":popover-open")) pal.hidePopover();
      else open("");
    }
  });
  // The sidebar's Go to… field hands what is typed over to the palette.
  var side = document.getElementById("goto-q");
  if (side) {
    side.addEventListener("input", function () {
      var v = side.value;
      side.value = "";
      open(v);
    });
    side.addEventListener("click", function () {
      open(side.value);
      side.value = "";
    });
  }
})();
