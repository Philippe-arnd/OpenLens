/**
 * The address of a page as a recording keeps it: origin, path and hash
 * route. The rest of a URL is left out, as in the events (`cleanUrl` and
 * `route` of the core SDK): reset tokens, magic links and access tokens
 * travel in query strings and fragments.
 *
 * No DOM here, so it is tested under Node.
 */

/** The route in a fragment (`#/notes`, `#!/notes`), empty when it is none. */
function hashRoute(hash: string): string {
  const m = /^!?(\/[^?#]*)/.exec(hash);
  return m?.[1] ?? "";
}

/** `address`, in quotes or not, without what stands before its host. */
export const fromHost = (address: string) => address.replace(/^(["']?\s*(?:[\w+.-]+:)?(?:\\?[\\/]){2,})[^/?#]*@/, "$1");

/** `href` with nothing but the page: no query string, no fragment but a
 * hash route. */
export function pageAddress(href: string): string {
  const at = href.indexOf("#");
  const route = at < 0 ? "" : hashRoute(href.slice(at + 1));
  const page = fromHost(href.split(/[?#]/)[0] ?? "");
  return route ? `${page}#${route}` : page;
}

/** The page of `href` as the events name it (`$pathname`): its path, or
 * path and hash route. Undefined when it is not an address. */
export function routeOf(href: string): string | undefined {
  try {
    const u = new URL(href);
    const route = hashRoute(u.hash.slice(1));
    return route ? u.pathname.replace(/\/$/, "") + route : u.pathname;
  } catch {
    return undefined;
  }
}
