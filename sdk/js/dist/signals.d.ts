/**
 * What the app says about its own features, as event properties. Pure, so
 * the rules on what is never sent can be tested without a browser. The
 * core has almost no room left (`scripts/size.mjs`): the server cleans,
 * cuts and checks the rest (`crates/event/src/search.rs`).
 */
type Props = Record<string, unknown>;
/** What a person did with an answer of an AI feature. */
export type AiOutcome = "shown" | "accepted" | "edited" | "rejected" | "retried" | "abandoned";
/** Labels of one answer, never its content: letters, digits and `-_.:/@+`, 64 at most. */
export interface AiAnswer {
    promptVersion?: string;
    model?: string;
    /** Your own id of the answer: its outcomes count once. */
    id?: string;
}
/** What became of one answer (#1101): the fields named here, whatever else `a` holds. */
export declare function aiProps(feature: string, outcome: AiOutcome, a?: AiAnswer): Props;
/** A search and how many results it gave (#1104): the text goes only with a search that found nothing. */
export declare function searchProps(query: string, results: number): Props;
export {};
