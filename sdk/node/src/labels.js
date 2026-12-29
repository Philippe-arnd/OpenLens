// The label the app gives a request (#1239, D-321): one more dimension of the
// route stats, such as `token`, `web` or `mcp:list_tasks`.
import { ID } from "./routes.js";

/** Distinct labels kept per stats window: the rest count under {@link OTHER}. */
export const MAX_LABELS = 50;
export const OTHER = "(other)";

/** Letters, digits and `-_.:/`: neither an address nor a sentence. The server
 * has the same rule (`crates/event/src/route_label.rs`). */
const LABEL = /^[\w.:/-]{1,64}$/;

/** May this text be a label? No part of it is an id. */
export function isLabel(text) {
  return LABEL.test(text) && !text.split(/[:/]/).some((part) => ID.test(part));
}

/** The labels of one stats window. */
export class Labels {
  names = new Set();
  window = "";

  /** `label` as it counts in `window`: itself, or {@link OTHER} when it cannot
   * be one or comes after too many others. */
  in(window, label) {
    if (this.window !== window) {
      this.window = window;
      this.names.clear();
    }
    if (!this.names.has(label)) {
      if (this.names.size >= MAX_LABELS || !isLabel(label)) return OTHER;
      this.names.add(label);
    }
    return label;
  }
}
