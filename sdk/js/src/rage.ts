/**
 * Rage clicks: 3 or more click gestures on the same element, each within
 * RAGE_MS of the click before (#998). A double-click (a 2nd click within
 * DOUBLE_MS of the 1st) is one gesture: two double-clicks are not rage.
 * DOM-free so it runs under `node --test`.
 */
export const RAGE_MS = 1000;
export const DOUBLE_MS = 500;

export class Rage<T> {
  private el: T | null = null;
  private n = 0;
  private t = 0;
  /** The last click closed a double-click: the next one starts a gesture. */
  private paired = false;

  /** A click on `el` at `now` (ms): is it a rage click? */
  hit(el: T, now: number): boolean {
    const dt = now - this.t;
    if (this.el !== el || dt >= RAGE_MS) {
      this.el = el;
      this.n = 1;
      this.paired = false;
    } else if (dt < DOUBLE_MS && !this.paired) {
      this.paired = true;
    } else {
      this.n++;
      this.paired = false;
    }
    this.t = now;
    return this.n >= 3;
  }
}
