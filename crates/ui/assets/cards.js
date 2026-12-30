// OpenLens: the cards of Next actions (see cards_script.rs). A swipe or an
// arrow key follows the previous or the next link of the card. It never
// decides anything: no form is sent from here.
(function () {
  "use strict";
  var still = matchMedia("(prefers-reduced-motion: reduce)");
  document.querySelectorAll(".ncard").forEach(function (card) {
    var from = null, moved = card.querySelector(".nc-card");
    function go(where) {
      var a = card.querySelector("[data-go=" + where + "]");
      if (a) a.click();
    }
    function end() {
      from = null;
      moved.style.translate = "";
    }
    card.addEventListener("pointerdown", function (e) {
      // A mouse selects text, and a control or a wide text has its own use.
      if (e.pointerType === "mouse" || !e.isPrimary || e.target.closest("a, button, input, summary, pre, table, [popover]")) return;
      from = { x: e.clientX, y: e.clientY };
    });
    card.addEventListener("pointermove", function (e) {
      if (from && !still.matches) moved.style.translate = e.clientX - from.x + "px";
    });
    card.addEventListener("pointerup", function (e) {
      if (!from) return;
      var x = e.clientX - from.x, y = e.clientY - from.y;
      end();
      if (Math.abs(x) > 80 && Math.abs(x) > 2 * Math.abs(y)) go(x < 0 ? "next" : "prev");
    });
    // The browser took it to scroll the page.
    card.addEventListener("pointercancel", end);
    card.addEventListener("keydown", function (e) {
      if (e.target !== card || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (e.key === "ArrowRight") go("next");
      else if (e.key === "ArrowLeft") go("prev");
    });
  });
})();
