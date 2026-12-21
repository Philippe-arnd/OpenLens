// OpenLens: toasts (#1028 B4, D-136, D-164). No dependency, no inline code.
// The server renders the message after a post as an inline banner
// (`p.notice.flash`), which is all a page without script shows. This file
// moves it to the bottom of the screen, adds a close button, and lets it go
// after about 5 s, paused while the pointer or the focus is on it.
(function () {
  "use strict";
  var t = document.querySelector("p.flash");
  if (!t) return;
  var timer;
  var x = document.createElement("button");
  x.type = "button";
  x.className = "toast-x";
  x.setAttribute("aria-label", "Close");
  x.textContent = "\u00d7";
  t.appendChild(x);
  t.classList.add("toast");
  document.body.appendChild(t);
  function hold() { clearTimeout(timer); }
  function wait() { hold(); timer = setTimeout(go, 5000); }
  function go() {
    hold();
    if (t.contains(document.activeElement)) {
      var m = document.getElementById("main");
      if (m) m.focus();
    }
    t.classList.add("out");
    setTimeout(function () { t.remove(); }, 160);
  }
  x.addEventListener("click", go);
  t.addEventListener("mouseenter", hold);
  t.addEventListener("focusin", hold);
  t.addEventListener("mouseleave", function () {
    if (!t.contains(document.activeElement)) wait();
  });
  t.addEventListener("focusout", function (e) {
    if (!t.contains(e.relatedTarget) && !t.matches(":hover")) wait();
  });
  t.addEventListener("keydown", function (e) {
    if (e.key === "Escape") go();
  });
  wait();
  // A reload does not show the message again.
  var u = new URL(location.href);
  if (u.searchParams.has("done")) {
    u.searchParams.delete("done");
    history.replaceState(null, "", u.pathname + u.search + u.hash);
  }
})();
