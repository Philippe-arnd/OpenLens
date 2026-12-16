/**
 * Rage clicks: 3 or more click gestures on the same element, each within
 * RAGE_MS of the click before (#998). A double-click (a 2nd click within
 * DOUBLE_MS of the 1st) is one gesture: two double-clicks are not rage.
 * DOM-free so it runs under `node --test`.
 */
export declare const RAGE_MS = 1000;
export declare const DOUBLE_MS = 500;
export declare class Rage<T> {
    private el;
    private n;
    private t;
    /** The last click closed a double-click: the next one starts a gesture. */
    private paired;
    /** A click on `el` at `now` (ms): is it a rage click? */
    hit(el: T, now: number): boolean;
}
