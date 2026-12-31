// The address of the page is where someone is in the app: that of each `navigation-view` with a `route`, see
// platforms/ROUTES.md. The app decides what is shown, and the address follows.
type RoutePart = { kind: "path" | "query" | "fragment"; name: string };

/** `inFragment` has the path after the `#`, for servers that only have files, and no page for each address. */
function pageRoutes(
    base: URL, inFragment: boolean, items: ReadonlyMap<string, Item>,
    navigate: (item: Item, route: string) => Promise<boolean>,
) {
    /** What was asked for and hasn't come yet, by the part of the address */
    const asked = new Map<string, string>();
    /** The routes that are shown, also if the address says something else for now */
    const shown = new Map<string, string>();
    const warned = new Set<string>();
    let hasActed = false;
    for (const kind of ["pointerdown", "keydown"])
        document.addEventListener(kind, () => (hasActed = true), { capture: true });

    const key = (part: RoutePart) => (part.kind === "query" ? "query " + part.name : part.kind);

    function partOf(item: Item): RoutePart | undefined {
        const { route, "route-part": part, "route-name": name } = item.props;
        if (typeof route !== "string") return undefined;
        if (part === "query") return { kind: "query", name: words(name) || "view" };
        // There is only one place for both.
        if (part === "fragment") return inFragment ? undefined : { kind: "fragment", name: "" };
        return { kind: "path", name: "" };
    }
    /** The view for each part. If several want the same one, that is the first. */
    function views() {
        const found = new Map<string, { item: Item; part: RoutePart }>();
        for (const item of items.values()) {
            const part = partOf(item);
            if (!part) continue;
            const first = found.get(key(part));
            if (!first) found.set(key(part), { item, part });
            else if (!warned.has(item.id)) {
                warned.add(item.id);
                console.warn(`${item.id} and ${first.item.id} both want the ${key(part)} of the address. See “route-part” and “private”.`);
            }
        }
        return found;
    }

    /** What an address says for a part, or nothing if it leaves that to the app */
    function read(url: URL, part: RoutePart) {
        if (part.kind === "query") return url.searchParams.get(part.name) ?? undefined;
        const hash = url.hash.slice(1);
        if (part.kind === "fragment") return hash || undefined;
        const path = inFragment ? hash : url.pathname.startsWith(base.pathname) ? url.pathname.slice(base.pathname.length) : "";
        return path && path !== "/" ? "/" + path.replace(/^\//, "") : undefined;
    }
    /** The app has already encoded it. What it forgot, `URL` does. */
    function write(url: URL, part: RoutePart, route: string) {
        if (part.kind === "query") url.searchParams.set(part.name, route);
        else if (part.kind === "fragment") url.hash = route;
        else if (inFragment) url.hash = route === "/" ? "" : route;
        else url.pathname = base.pathname + route.replace(/^\/+/, "");
    }
    const isSame = (a: string, b: string) => {
        const plain = (text: string) => {
            try {
                return decodeURI(text);
            } catch {
                return text;
            }
        };
        return plain(a) === plain(b);
    };

    function go(item: Item, part: RoutePart, route: string) {
        const at = key(part);
        asked.set(at, route);
        void navigate(item, route).then((isHandled) => {
            // It isn't there any more, or something has to be saved first. If the app says that it goes there, this may take a bit.
            setTimeout(() => {
                if (asked.get(at) !== route) return;
                asked.delete(at);
                update();
            }, isHandled ? 2000 : 0);
        });
    }

    /** After objects have changed */
    function update() {
        const url = new URL(location.href), all = views();
        let isStep = hasActed && shown.size > 0;
        for (const [at, { item, part }] of all) {
            const route = words(item.props.route), wanted = asked.get(at);
            if (!shown.has(at) && wanted === undefined) {
                // It is new. An address that says where to go counts more than where the app begins.
                const first = read(url, part);
                shown.set(at, route);
                if (first !== undefined && !isSame(first, route)) {
                    go(item, part, first);
                    continue;
                }
                isStep = false;
            } else if (wanted !== undefined) {
                if (shown.get(at) === route && !isSame(wanted, route)) continue;
                asked.delete(at);
                isStep = false;
            }
            shown.set(at, route);
            write(url, part, route);
        }
        for (const at of [...shown.keys()]) {
            if (all.has(at)) continue;
            shown.delete(at);
            asked.delete(at);
            if (at.startsWith("query ")) url.searchParams.delete(at.slice(6));
        }
        if (url.href === location.href) return;
        if (isStep) history.pushState(null, "", url);
        else history.replaceState(null, "", url);
        hasActed = false;
    }

    // Back and forward, and an address that someone has changed
    window.addEventListener("popstate", () => {
        const url = new URL(location.href);
        for (const [at, { item, part }] of views()) {
            const wanted = read(url, part) ?? "/", now = shown.get(at);
            if (now !== undefined && !isSame(wanted, now)) go(item, part, wanted);
            else asked.delete(at);
        }
        hasActed = false;
    });
    return { update };
}
