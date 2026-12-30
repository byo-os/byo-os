// Resolve the safe-area contract over the linked DOM, including projected
// slots. Each descendant inherits only space its ancestors haven't consumed.
interface SafeContext {
    edges: number[];
    corners: number[];
    phone: boolean;
}
function safeValues(values: number[], spec: Prop) {
    if (typeof spec !== "string") return;
    const words = spec.trim().split(/\s+/);
    const indices = [
        [0, 0, 0, 0],
        [0, 1, 0, 1],
        [0, 1, 2, 1],
        [0, 1, 2, 3],
    ][words.length - 1];
    indices?.forEach((index, i) => {
        const n = layoutNumber(words[index].replace(/px$/, ""));
        if (n !== undefined) values[i] = Math.max(0, n);
    });
}

const toolbarHeights = new Map([
    ["toolbar", 52],
    ["toolbar-md", 48],
    ["toolbar-sm", 44],
]);
function safeSpacing(value: string, height: boolean) {
    if (!value) return 0;
    if (value === "px") return 1;
    if (height && toolbarHeights.has(value)) return toolbarHeights.get(value);
    if (value === "toolbar") return 12;
    if (/^\[\d+(?:\.\d+)?px\]$/.test(value)) return Number(value.slice(1, -3));
    if (/^\d+(?:\.\d+)?$/.test(value)) return Number(value) * 4;
    return undefined;
}

function safeLayout(root: HTMLElement) {
    const entries = new Map<HTMLElement, { props: Props; tokens: string[]; previous: Map<string, string> }>();
    const sides = ["top", "right", "bottom", "left"];
    const axes: Record<string, string> = {
        "": "trbl",
        x: "rl",
        y: "tb",
        t: "t",
        r: "r",
        b: "b",
        l: "l",
        inset: "trbl",
        "inset-x": "rl",
        "inset-y": "tb",
        top: "t",
        right: "r",
        bottom: "b",
        left: "l",
    };
    function resolve() {
        const cache = new Map<HTMLElement, SafeContext>();
        const base: SafeContext = {
            edges: [0, 0, 0, 0],
            corners: [0, 0, 0, 0],
            phone:
                root.dataset.screen === "phone" ||
                (root.dataset.screen !== "desktop" && root.clientWidth < 600),
        };
        function inside(el: HTMLElement | null): SafeContext {
            if (!el || el === root) return base;
            const saved = cache.get(el);
            if (saved) return saved;
            const parent = inside(el.parentElement);
            const entry = entries.get(el);
            if (!entry) {
                cache.set(el, parent);
                return parent;
            }
            const { props, tokens, previous } = entry;
            const edges = parent.edges.slice(),
                corners = parent.corners.slice();
            const phone = props.device ? props.device === "phone" || props.device === "watch" : parent.phone;
            const changes = new Map<string, string>();
            for (const token of tokens) {
                const variant = /^(phone|desktop):/.exec(token);
                if (variant && (variant[1] === "phone") !== phone) continue;
                const name = token.slice(variant?.[0].length ?? 0);
                if (variant && name === "hidden") {
                    changes.set("display", "none");
                    continue;
                }
                if (variant) {
                    const size = /^([wh])-(auto|full|control|[0-9.]+)$/.exec(name);
                    if (size) {
                        const n = size[2];
                        changes.set(
                            size[1] === "w" ? "width" : "height",
                            n === "auto"
                                ? "auto"
                                : n === "full"
                                  ? "100%"
                                  : n === "control"
                                    ? "var(--control-size,38px)"
                                    : Number(n) * 4 + "px",
                        );
                        continue;
                    }
                    const py = /^py-(\d+)$/.exec(name);
                    if (py) {
                        changes.set("padding-top", Number(py[1]) * 4 + "px");
                        changes.set("padding-bottom", Number(py[1]) * 4 + "px");
                        continue;
                    }
                }
                const match =
                    /^(p[xytrbl]?|m[xytrbl]?|inset(?:-[xy])?|top|right|bottom|left|h|min-h|max-h)-safe(?:-(top|bottom))?(?:-(offset|or)-(.+))?$/.exec(
                        name,
                    );
                if (!match) continue;
                const [, key, beside, mode, amount] = match;
                const height = key === "h" || key.endsWith("-h");
                let size = safeSpacing(amount, height);
                if (size === undefined) continue;
                if (height && phone && toolbarHeights.has(amount)) size = Math.max(size, 52);
                const value = (n: number) => (mode === "or" ? Math.max(n, size) : n + size) + "px";
                if (height) {
                    if (!beside) continue;
                    const n = parent.edges[beside === "top" ? 0 : 2];
                    const below =
                        phone && beside === "top" && key !== "max-h" && mode === "or" && size > 0 && n > 0;
                    changes.set(key.slice(0, -1) + "height", below ? n + size + "px" : value(n));
                    if (below) {
                        changes.set("padding-top", n + "px");
                        edges[0] = 0;
                    }
                    continue;
                }
                const prefix = key.startsWith("p") ? "padding-" : key.startsWith("m") ? "margin-" : "";
                const selected = axes[prefix ? key.slice(1) : key];
                if (!selected || (beside && /[tb]/.test(selected))) continue;
                for (const side of selected) {
                    const i = "trbl".indexOf(side);
                    const property = prefix + sides[i];
                    if (beside) {
                        const corner = beside === "top" ? (i === 3 ? 0 : 1) : i === 3 ? 3 : 2;
                        changes.set(property, value(parent.corners[corner]));
                        corners[corner] = 0;
                    } else {
                        changes.set(property, value(parent.edges[i]));
                        edges[i] = corners[i] = corners[(i + 1) % 4] = 0;
                    }
                }
            }
            for (const [key, old] of previous)
                if (!changes.has(key)) {
                    el.style.setProperty(key, old);
                    previous.delete(key);
                }
            for (const [key, value] of changes) {
                if (
                    props[key] !== undefined ||
                    (key.startsWith("padding-") && props.padding !== undefined) ||
                    (key.startsWith("margin-") && props.margin !== undefined)
                )
                    continue;
                if (!previous.has(key)) previous.set(key, el.style.getPropertyValue(key));
                if (el.style.getPropertyValue(key) !== value) el.style.setProperty(key, value);
            }
            if (!phone && props.decorations === "overlay") {
                const bar = String(props["bar-height"] ?? "36");
                edges[0] = toolbarHeights.get(bar) ?? Math.max(0, layoutNumber(bar) ?? 36);
            }
            safeValues(edges, props["safe-area"]);
            safeValues(corners, props["safe-corners"]);
            const result = { edges, corners, phone };
            cache.set(el, result);
            return result;
        }
        for (const el of entries.keys()) if (root.contains(el)) inside(el);
    }
    const observer = new ResizeObserver(resolve);
    observer.observe(root);
    function update(el: HTMLElement, props: Props) {
        const tokens = [...el.classList].filter((t) => t.includes("-safe") || /^(phone|desktop):/.test(t));
        if (
            tokens.length ||
            props["safe-area"] ||
            props["safe-corners"] ||
            props.device ||
            props.decorations === "overlay"
        )
            entries.set(el, { props, tokens, previous: new Map() });
        else entries.delete(el);
    }
    return { update, resolve, remove: (el: HTMLElement) => entries.delete(el) };
}

// Desktop limits apply while there is room. Keep a phone-sized guest inside
// the actual host pane, including when Session Files is open.
function windowLimits(el: HTMLElement, props: Props) {
    for (const axis of ["width", "height"]) {
        const number = (key: string) => layoutNumber(String(props[key] ?? "").replace(/px$/, ""));
        const minimum = number("min-" + axis),
            maximum = number("max-" + axis);
        if (minimum !== undefined && minimum >= 0)
            el.style.setProperty("min-" + axis, `min(100%, ${minimum}px)`);
        if (maximum !== undefined && maximum > 0)
            el.style.setProperty("max-" + axis, `min(100%, ${maximum}px)`);
    }
    if (flag(props["fit-height"]) && (flag(props.fixed) || flag(props.sheet))) {
        el.style.height = "fit-content";
        if (!el.style.maxHeight) el.style.maxHeight = "100%";
        el.style.overflowY = "auto";
    }
    if (props.decorations === "none") {
        el.style.borderRadius = "0";
        el.style.boxShadow = "none";
        el.style.backgroundColor = "transparent";
    }
}
