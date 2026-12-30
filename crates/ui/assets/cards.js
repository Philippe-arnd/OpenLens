// OpenLens: the cards of Next actions (see cards_script.rs). A swipe, a drag
// with the mouse or an arrow key follows the previous or the next link of the
// card, which leaves with a short movement (none with reduced motion). It
// never decides anything: no form is sent from here.
(function () {
  "use strict";
  var still = matchMedia("(prefers-reduced-motion: reduce)");
  document.querySelectorAll(".ncard").forEach(function (card) {
    var from = null, dragged = false, leaving = false, moved = card.querySelector(".nc-card");
    function go(where) {
      var a = card.querySelector("[data-go=" + where + "]");
      if (a) a.click();
    }
    function end() {
      from = null;
      dragged = false;
      moved.style.translate = "";
      card.classList.remove("dragged");
    }
    card.addEventListener("click", function (e) {
      var a = e.target.closest("[data-go]");
      if (!a || leaving || still.matches || !moved.animate || e.ctrlKey || e.metaKey || e.shiftKey) return;
      e.preventDefault();
      leaving = true;
      var at = moved.style.translate || "0px", way = a.dataset.go === "next" ? "-140px" : "140px";
      moved.animate([{ translate: at, opacity: 1 }, { translate: way, opacity: 0 }], { duration: 160, easing: "ease-in" })
        .finished.catch(function () { /* cut short: the card changes all the same */ }).then(function () {
          a.click();
          leaving = false;
        });
    });
    card.addEventListener("pointerdown", function (e) {
      end();
      // A control or a wide text has its own use, and a mouse selects the
      // text of a card that is open.
      if (!e.isPrimary || e.button || e.target.closest("a, button, input, textarea, select, summary, pre, table, [popover]")) return;
      if (e.pointerType === "mouse" && card.querySelector(".nc-open[open]")) return;
      from = { x: e.clientX, y: e.clientY };
    });
    card.addEventListener("pointermove", function (e) {
      if (!from) return;
      // The button was let go outside of the card.
      if (e.pointerType === "mouse" && !(e.buttons & 1)) return end();
      var x = e.clientX - from.x;
      if (!dragged && Math.abs(x) > 8) {
        dragged = true;
        if (e.pointerType === "mouse") {
          card.setPointerCapture(e.pointerId);
          card.classList.add("dragged");
          getSelection().removeAllRanges();
        }
      }
      if (dragged && !still.matches) moved.style.translate = x + "px";
    });
    card.addEventListener("pointerup", function (e) {
      if (!from) return;
      var x = e.clientX - from.x, y = e.clientY - from.y;
      if (Math.abs(x) > 80 && Math.abs(x) > 2 * Math.abs(y)) go(x < 0 ? "next" : "prev");
      end();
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
