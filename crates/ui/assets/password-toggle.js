// OpenLens: show or hide what was typed in a password field (#827, D-132).
// The only script of the sign-in and password pages: no dependency, no
// inline code. Each `button.pw-toggle` is rendered hidden and names its
// fields in `aria-controls`; without this script nothing changes.
(function () {
  "use strict";
  document.querySelectorAll("button.pw-toggle").forEach(function (b) {
    var fields = (b.getAttribute("aria-controls") || "")
      .split(" ")
      .map(function (id) { return document.getElementById(id); })
      .filter(function (f) { return f && f.type === "password"; });
    if (!fields.length) return;
    function set(show) {
      fields.forEach(function (f) { f.type = show ? "text" : "password"; });
      b.setAttribute("aria-pressed", show ? "true" : "false");
      b.textContent = show ? "Hide password" : "Show password";
    }
    b.addEventListener("click", function () {
      set(b.getAttribute("aria-pressed") !== "true");
    });
    // The form never sends a field typed as text.
    var form = fields[0].form;
    if (form) form.addEventListener("submit", function () { set(false); });
    b.hidden = false;
  });
})();
