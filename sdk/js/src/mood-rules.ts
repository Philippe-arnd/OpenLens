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
export const EVERY_DAYS = 30;
const DAY_MS = 86_400_000;

/** The browser is due to be asked: never asked, or last asked
 * [`EVERY_DAYS`] days ago or more. `last` is the stored time (ms); a time
 * ahead of the clock (a clock set back) waits until it has passed. */
export function due(last: string | null | undefined, now: number): boolean {
  const t = Number(last);
  if (!last || !Number.isFinite(t)) return true;
  return now - t >= EVERY_DAYS * DAY_MS;
}

/** The languages the prompt speaks. */
export type Lang = "en" | "fr" | "de" | "es" | "pt";

/** The page's language (`<html lang>`) when the prompt speaks it, else
 * English. */
export function lang(htmlLang: string | null | undefined): Lang {
  const l = (htmlLang ?? "").trim().slice(0, 2).toLowerCase();
  return l === "fr" || l === "de" || l === "es" || l === "pt" ? l : "en";
}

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

export const WORDS: Record<Lang, Words> = {
  en: {
    question: "How's it going today?",
    levels: ["Not great", "Okay", "Great"],
    why: "What got in the way?",
    optional: "(optional)",
    send: "Send",
    thanks: "Thanks!",
    close: "Close",
  },
  fr: {
    question: "Comment ça se passe aujourd’hui\u00a0?",
    levels: ["Pas terrible", "Ça va", "Très bien"],
    why: "Qu’est-ce qui vous a gêné\u00a0?",
    optional: "(facultatif)",
    send: "Envoyer",
    thanks: "Merci\u00a0!",
    close: "Fermer",
  },
  de: {
    question: "Wie läuft es heute?",
    levels: ["Nicht gut", "Okay", "Sehr gut"],
    why: "Was hat Sie aufgehalten?",
    optional: "(optional)",
    send: "Senden",
    thanks: "Danke!",
    close: "Schließen",
  },
  es: {
    question: "¿Qué tal va todo hoy?",
    levels: ["No muy bien", "Bien", "Genial"],
    why: "¿Qué te lo puso difícil?",
    optional: "(opcional)",
    send: "Enviar",
    thanks: "¡Gracias!",
    close: "Cerrar",
  },
  pt: {
    question: "Como está indo hoje?",
    levels: ["Não muito bem", "Ok", "Ótimo"],
    why: "O que atrapalhou?",
    optional: "(opcional)",
    send: "Enviar",
    thanks: "Obrigado!",
    close: "Fechar",
  },
};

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
export const AFTER_SUCCESS_MS = 2_000;
/** Without a success: quiet this long... */
export const QUIET_MS = 10_000;
/** ...once the page has been used this long... */
export const ENGAGED_MS = 60_000;
/** ...with at least this many clicks, keys or touches. */
export const ENGAGED_INPUTS = 3;

/** Now is a calm moment to ask: never while typing or with the tab hidden;
 * a short quiet after a success event, or a longer one once the person has
 * used the page for a while. */
export function calm(m: Moment): boolean {
  if (m.typing || m.hidden) return false;
  const quiet = m.now - m.lastInput;
  if (m.success !== undefined && m.now - m.success >= AFTER_SUCCESS_MS && quiet >= AFTER_SUCCESS_MS) return true;
  return m.now - m.since >= ENGAGED_MS && m.inputs >= ENGAGED_INPUTS && quiet >= QUIET_MS;
}
