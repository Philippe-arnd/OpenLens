// OpenLens: filters that apply themselves (#1028 B4, D-136, D-164). No
// dependency, no inline code. A filter form marked `data-autosubmit` is a
// plain GET form with an Apply button, which is all a page without script
// shows. This file submits it as soon as a select, a radio or a checkbox
// changes, and hides Apply when no field of the form needs typing.
(function () {
  "use strict";
  var PICK = "select, input[type=radio], input[type=checkbox]";
  var TYPED = "textarea, input:not([type=hidden]):not([type=radio]):not([type=checkbox])";
  document.querySelectorAll("form[data-autosubmit]").forEach(function (f) {
    if (!f.querySelector(TYPED)) {
      f.querySelectorAll("button[type=submit]").forEach(function (b) { b.hidden = true; });
    }
    f.addEventListener("change", function (e) {
      if (!e.target.matches(PICK)) return;
      if (f.requestSubmit) f.requestSubmit();
      else f.submit();
    });
  });
})();
