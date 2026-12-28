/**
 * What the app says about its own features, as event properties. Pure, so
 * the rules on what is never sent can be tested without a browser. The
 * core has almost no room left (`scripts/size.mjs`): the server cleans,
 * cuts and checks the rest (`crates/event/src/search.rs`).
 */
type Props = Record<string, unknown>;

/** A search and how many results it gave (#1104): the text goes only with a search that found nothing. */
export function searchProps(query: string, results: number): Props {
  return { $results: results, $text: results === 0 ? query : undefined };
}
