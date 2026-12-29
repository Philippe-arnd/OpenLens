/**
 * What the dashboard player decides without the page: whose key it is, and
 * where a recording shows a page.
 *
 * No DOM here, so it is tested under Node.
 */
import type { Ev } from "./gaps";
/** The part of a focused element [`takesKey`] reads. */
export interface Focused {
    tagName?: string;
    type?: string;
    isContentEditable?: boolean;
}
/** Does the focused element use this key itself (typing, choosing, a
 * button pressed with Space)? The player then leaves it alone. The seek
 * bar is the player's own. */
export declare function takesKey(t: Focused, key: string): boolean;
/** When a recording shows the page `path`, in ms from its first event:
 * the first visit long enough for the page to draw itself, else the
 * longest one. Undefined when it shows it nowhere. */
export declare function pictureOf(events: readonly Ev[], path: string): number | undefined;
