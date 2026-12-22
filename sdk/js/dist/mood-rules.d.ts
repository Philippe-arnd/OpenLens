/**
 * The mood check's rules (#1083, D-177), DOM-free so they are tested: when
 * a browser is due to be asked, the page's language and its words, and
 * whether now is a calm moment to ask.
 */
/** What the core SDK hands the prompt (`window.__openlensMood`). */
export interface MoodBridge {
    /** The success events the prompt may follow (the feature map's). */
    after: string[];
    /** The prefix of the SDK's stored keys (`openlens_<key>`). */
    key: string;
    /** Consent is granted and the person is not identified as internal. */
    allowed: () => boolean;
    /** A micro-survey is open. */
    busy: () => boolean;
    /** The SDK's `track`. */
    track: (event: string, props?: Record<string, unknown>) => void;
    /** The SDK's `flush` (`true`: the page is going away). */
    flush: (beacon?: boolean) => void;
    /** Set by the prompt: the core passes it each tracked event. */
    seen?: (event: string) => void;
    /** Set by the prompt while it is open. */
    open?: boolean;
}
/** Days between two prompts in one browser, counted from when it shows
 * (the server's `mood::EVERY_DAYS`). */
export declare const EVERY_DAYS = 30;
/** The browser is due to be asked: never asked, or last asked
 * [`EVERY_DAYS`] days ago or more. `last` is the stored time (ms); a time
 * ahead of the clock (a clock set back) waits until it has passed. */
export declare function due(last: string | null | undefined, now: number): boolean;
/** The languages the prompt speaks. */
export type Lang = "en" | "fr" | "de" | "es" | "pt";
/** The page's language (`<html lang>`) when the prompt speaks it, else
 * English. */
export declare function lang(htmlLang: string | null | undefined): Lang;
/** The prompt's words in one language. */
export interface Words {
    question: string;
    /** Level 1 (not great), 2 (okay) and 3 (great). */
    levels: [string, string, string];
    /** After *not great*. */
    why: string;
    optional: string;
    send: string;
    thanks: string;
    close: string;
}
export declare const WORDS: Record<Lang, Words>;
/** The page now, as [`calm`] reads it (times in ms). */
export interface Moment {
    now: number;
    /** The last click, key, touch or scroll. */
    lastInput: number;
    /** When the prompt started watching. */
    since: number;
    /** Clicks, keys and touches since then. */
    inputs: number;
    /** When a success event came, if one did. */
    success?: number;
    /** A form field has focus. */
    typing: boolean;
    /** The tab is hidden. */
    hidden: boolean;
}
/** Quiet this long after a success event before asking. */
export declare const AFTER_SUCCESS_MS = 2000;
/** Without a success: quiet this long... */
export declare const QUIET_MS = 10000;
/** ...once the page has been used this long... */
export declare const ENGAGED_MS = 60000;
/** ...with at least this many clicks, keys or touches. */
export declare const ENGAGED_INPUTS = 3;
/** Now is a calm moment to ask: never while typing or with the tab hidden;
 * a short quiet after a success event, or a longer one once the person has
 * used the page for a while. */
export declare function calm(m: Moment): boolean;
