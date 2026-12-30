/**
 * The address of a page as a recording keeps it: origin, path and hash
 * route. The rest of a URL is left out, as in the events (`cleanUrl` and
 * `route` of the core SDK): reset tokens, magic links and access tokens
 * travel in query strings and fragments.
 *
 * No DOM here, so it is tested under Node.
 */
/** `address`, in quotes or not, without what stands before its host. */
export declare const fromHost: (address: string) => string;
/** `href` with nothing but the page: no query string, no fragment but a
 * hash route. */
export declare function pageAddress(href: string): string;
/** The page of `href` as the events name it (`$pathname`): its path, or
 * path and hash route. Undefined when it is not an address. */
export declare function routeOf(href: string): string | undefined;
