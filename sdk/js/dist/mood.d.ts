/**
 * The mood check (#1083, D-177), a separate bundle served at `/m.js`: one
 * question, "How's it going today?", with three answers, asked after a
 * success event or at a calm moment, at most once every 30 days in a
 * browser. The core SDK loads it only while the project has it on and the
 * browser is due, and hands it `window.__openlensMood`.
 *
 * Two events at most: `$mood_shown` when it shows, `$mood` when the person
 * answers (`$level` 1 to 3; after *not great*, an optional `$text`, held
 * until it is sent, the prompt closed or the page left). Closing it sends
 * nothing more. The card lives in a shadow root styled by a constructed
 * sheet (no inline style, for strict CSPs), is left out of replays and of
 * click capture, and has no motion for people who ask for less.
 */
import { type MoodBridge } from "./mood-rules";
declare global {
    interface Window {
        __openlensMood?: MoodBridge;
    }
}
export {};
