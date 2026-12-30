// Info bubbles open on hover too: see info_script.rs.
(function () {
  "use strict";
  document.querySelectorAll(".kpi-info").forEach(function (b) {
    var d = b.nextElementSibling, timer, hovered;
    function shown() {
      return d.matches(":popover-open");
    }
    function move(e) {
      if (e.pointerType != "mouse") return;
      clearTimeout(timer);
      timer = setTimeout(function () {
        if (e.type == "pointerleave") hovered && d.hidePopover();
        else if (!shown() && !document.querySelector(":popover-open:not(.kpi-def, :has(#" + d.id + "))")) {
          d.showPopover({ source: b });
          hovered = 1;
        }
      }, 200);
    }
    [b, d].forEach(function (x) {
      x.onpointerenter = x.onpointerleave = move;
    });
    b.onclick = function (e) {
      clearTimeout(timer);
      if (hovered && shown()) e.preventDefault();
      hovered = 0;
    };
  });
})();
