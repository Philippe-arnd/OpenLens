/** The part of an element this module reads (a DOM `Element` fits). */
export interface El {
    tagName: string;
    closest(selector: string): unknown;
    getAttribute(name: string): string | null;
}
/** The fields of an rrweb event read here, whatever its type. */
export interface RecEvent {
    type: number;
    timestamp: number;
    data?: unknown;
}
/** `text` as it is where the app says it is safe to show, else masked. */
export declare function mask(text: string, el: El | null | undefined): string;
/** Rewrite `e` in place. `find` gives the element of an rrweb id; `href`
 * is the address of the page. */
export declare function scrub(e: RecEvent, find: (id: number) => El | null | undefined, href: string): void;
