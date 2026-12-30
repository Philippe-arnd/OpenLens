// OpenLens: copy a block to paste into a coding agent (#841, D-135), and
// print a page (#1443). No dependency, no inline code. Each `button.copy` is
// rendered hidden and names its block in `aria-controls`; without this script
// the block stays selectable whole by one click. `button.print` is hidden too.
(function () {
  "use strict";
  document.querySelectorAll("button.print").forEach(function (b) {
    var opened = [];
    addEventListener("beforeprint", function () {
      document.querySelectorAll("main details:not([open], .no-print)").forEach(function (d) { d.open = true; opened.push(d); });
    });
    addEventListener("afterprint", function () {
      opened.splice(0).forEach(function (d) { d.open = false; });
    });
    b.addEventListener("click", function () { print(); });
    b.hidden = false;
  });
  if (!navigator.clipboard) return;
  document.querySelectorAll("button.copy").forEach(function (b) {
    var block = document.getElementById(b.getAttribute("aria-controls") || "");
    var said = b.nextElementSibling;
    if (!block) return;
    var label = b.textContent;
    b.addEventListener("click", function () {
      navigator.clipboard.writeText(block.textContent).then(
        function () { b.textContent = "Copied"; if (said) said.textContent = "Copied to the clipboard."; },
        function () { if (said) said.textContent = "Select and copy it."; }
      );
      setTimeout(function () { b.textContent = label; if (said) said.textContent = ""; }, 2000);
    });
    b.hidden = false;
  });
})();
