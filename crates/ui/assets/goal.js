// OpenLens: the dialog that sets a goal (see goal_script.rs). No dependency,
// no inline code. The rule of the reading is openlens_engine's `standing`.
(function () {
  "use strict";
  // How the value of `m` stands against `target`, both in its own units.
  function standing(m, target) {
    if (m.now == null || !isFinite(target)) return "none";
    var ranged = m.low != null && m.high != null;
    if (!m.exact && !ranged) return "none";
    if (m.exact) return (m.up ? m.now >= target : m.now <= target) ? "better" : "worse";
    if (m.low <= target && target <= m.high) return "close";
    return m.low > target === !!m.up ? "better" : "worse";
  }
  // The next multiple of `step` above (`by` 1) or below (-1), never under 0.
  function stepped(value, step, by) {
    var n = value / step;
    n = by > 0 ? Math.floor(n + 1e-6) + 1 : Math.ceil(n - 1e-6) - 1;
    return +(Math.max(0, n) * step).toPrecision(10);
  }
  if (typeof module === "object") {
    module.exports = { standing: standing, stepped: stepped };
    return;
  }

  var d = document.getElementById("set-goal");
  if (!d || !d.showPopover) return;
  var kpi = d.querySelector("#goal-kpi"), target = d.querySelector("#goal-target");
  var offered = d.querySelector("[name=offered]"), today = d.querySelector(".goal-today");
  var status = today.querySelector("[role=status]"), line = today.querySelector("[data-line]");
  var opener = document.querySelector("[data-opener]"), timer;

  function measure() {
    var o = kpi.selectedOptions[0].dataset, n = function (v) { return v === undefined ? null : +v; };
    return { up: "up" in o, share: "share" in o, exact: "exact" in o, now: n(o.now), low: n(o.low), high: n(o.high),
      step: +o.step, offered: o.offered, said: o.said };
  }
  function typed() {
    return target.value.trim() === "" ? NaN : +target.value;
  }
  // The marks of the line, placed as `range_line` of shapes.rs does.
  function draw(m, t, s) {
    var all = [m.now, m.low, m.high, t].filter(function (v) { return v != null; });
    var low = Math.min.apply(null, all), high = Math.max.apply(null, all);
    var x = function (v) { return high > low ? 8 + 84 * (v - low) / (high - low) : 50; };
    var set = function (what, of) {
      var mark = line.querySelector("." + what);
      Object.keys(of).forEach(function (k) { mark.setAttribute(k, of[k] + "%"); });
      return mark;
    };
    line.className = s === "none" ? "gl-quiet" : "";
    line.firstElementChild.setAttribute("class", "rline tone-" + s);
    set("wanted", m.up ? { x: x(t), width: 100 - x(t) } : { x: 0, width: x(t) });
    set("value", { cx: x(m.now) });
    set("goal", { x1: x(t), x2: x(t) });
    var ranged = m.low != null && m.high != null;
    set("range", ranged ? { x1: x(m.low), x2: x(m.high) } : {}).setAttribute("visibility", ranged ? "visible" : "hidden");
  }
  function read() {
    var m = measure(), t = typed();
    if (m.share) t /= 100;
    var s = !isFinite(t) || m.now == null ? "" : standing(m, t);
    today.hidden = !s;
    if (s) draw(m, t, s);
    status.querySelectorAll("[data-reading]").forEach(function (p) {
      p.hidden = p.dataset.reading !== s;
    });
  }
  // Said once the typing stops, not at each key.
  function soon() {
    clearTimeout(timer);
    timer = setTimeout(read, 500);
  }
  function label() {
    var m = measure();
    d.querySelector("[data-side]").textContent = m.up ? "At least" : "At most";
    d.querySelector("[data-unit]").hidden = !m.share;
    d.querySelector("[data-said-here]").textContent = m.said;
  }
  function pick() {
    target.value = measure().offered;
    if (offered) offered.value = "";
    label();
    read();
  }

  kpi.addEventListener("change", pick);
  target.addEventListener("input", soon);
  d.querySelectorAll("[data-step-by]").forEach(function (b) {
    b.hidden = false;
    b.addEventListener("click", function () {
      var m = measure(), t = typed();
      var next = isNaN(t) ? +m.offered : stepped(t, m.step, +b.dataset.stepBy);
      target.value = m.share ? Math.min(100, next) : next;
      soon();
    });
  });
  label();
  read();

  // The page came with it open (a link followed, or a post refused): the
  // same dialog, over the page.
  if (d.open) {
    d.removeAttribute("open");
    d.showPopover();
    // The address of a refused change answers a post alone.
    history.replaceState(null, "", location.pathname.replace(/\/goals\/.*/, "/goals"));
  }
  document.querySelectorAll("a[data-set]").forEach(function (a) {
    a.addEventListener("click", function (e) {
      // In the dialog of one goal, its measure does not change.
      if (kpi.disabled || e.ctrlKey || e.metaKey || e.shiftKey || e.button) return;
      e.preventDefault();
      opener = a;
      if (a.dataset.set && a.dataset.set !== kpi.value) {
        kpi.value = a.dataset.set;
        pick();
      }
      d.showPopover();
    });
  });
  d.addEventListener("toggle", function (e) {
    var at = document.activeElement;
    if (e.newState === "closed" && opener && (at === document.body || d.contains(at))) opener.focus();
  });
  // Tab stays in the dialog.
  d.addEventListener("keydown", function (e) {
    if (e.key !== "Tab" || !d.matches(":popover-open")) return;
    var all = [].filter.call(d.querySelectorAll("a[href], button, input:not([type=hidden]), select, summary"), function (x) {
      return !x.disabled && (x.checkVisibility ? x.checkVisibility() : x.offsetParent);
    });
    var edge = e.shiftKey ? all[0] : all[all.length - 1];
    if (document.activeElement === edge) {
      e.preventDefault();
      (e.shiftKey ? all[all.length - 1] : all[0]).focus();
    }
  });
})();
