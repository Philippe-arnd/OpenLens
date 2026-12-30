// OpenLens: action dialogs (#1028 B2, D-136, D-164). No dependency, no
// inline code. Each `dialog.action-dialog` is a native popover opened by its
// button without any script; this file only adds comfort: the first field
// takes the focus on open, the focus goes back to the opener on close, and
// Escape (or Cancel) also closes a dialog the server rendered open after a
// failed post, which the browser shows in the page rather than as a popover.
(function () {
  "use strict";
  if (!HTMLElement.prototype.hasOwnProperty("popover")) return;
  var FIELD = "input:not([type=hidden]):not([disabled]), select:not([disabled]), textarea:not([disabled])";
  document.querySelectorAll("dialog.action-dialog").forEach(function (d) {
    var opener = document.querySelector('[popovertarget="' + d.id + '"]:not([popovertargetaction=hide])');
    // Several buttons may open the same dialog: the focus goes back to the
    // one that was used.
    d.addEventListener("beforetoggle", function (e) {
      var a = document.activeElement;
      if (e.newState === "open" && a && a.getAttribute("popovertarget") === d.id) opener = a;
    });
    d.addEventListener("toggle", function (e) {
      if (e.newState === "open") {
        var f = d.querySelector(FIELD);
        if (f) f.focus();
      } else if (opener && d.contains(document.activeElement)) {
        opener.focus();
      }
    });
    // A dialog over its page (`.scrim`) closes by going back to it: its
    // cross is a link, which works without this script.
    var scrim = d.closest(".scrim"), back = scrim && scrim.querySelector("a[data-close]");
    function shut() {
      if (back) back.click();
      else if (d.matches(":popover-open")) d.hidePopover();
      else if (d.open) d.close();
      if (opener) opener.focus();
    }
    if (back) scrim.addEventListener("click", function (e) { if (e.target === scrim) shut(); });
    (back ? document : d).addEventListener("keydown", function (e) {
      if (e.key === "Escape" && d.open && !d.matches(":popover-open")) {
        e.preventDefault();
        shut();
      }
    });
    // Cancel of a dialog rendered open closes it with `method=dialog`; once
    // reopened as a popover, the same button hides the popover.
    d.querySelectorAll("button[formmethod=dialog]").forEach(function (b) {
      b.addEventListener("click", function (e) {
        e.preventDefault();
        shut();
      });
    });
  });
  // A link to `page#<dialog id>` (the Ctrl K palette's actions) opens it,
  // then drops the fragment: a reload does not reopen it, and the same link
  // followed again changes the address once more. A link to a line of a list
  // (`releases#release-v2`) opens the line and keeps its fragment.
  function fromHash() {
    var id = location.hash.slice(1);
    try { id = decodeURIComponent(id); } catch (e) { /* as written */ }
    var d = id && document.getElementById(id);
    if (d && d.matches("details.lline") && !d.open) {
      d.open = true;
      d.scrollIntoView();
    }
    // Its heading's id too: links kept from before name it.
    d = d && d.closest("dialog.action-dialog");
    if (d) {
      if (!d.open && !d.matches(":popover-open")) d.showPopover();
      history.replaceState(null, "", location.pathname + location.search);
    }
  }
  fromHash();
  window.addEventListener("hashchange", fromHash);
  // A page that follows what happens (Uptime) loads again every so many
  // seconds, but not over an open dialog or something typed.
  var again = document.querySelector("[data-reload]"), typed = false;
  if (again) {
    document.addEventListener("input", function () { typed = true; });
    setInterval(function () {
      if (!typed && !document.querySelector("dialog[open], :popover-open")) location.reload();
    }, again.dataset.reload * 1000);
  }
})();
