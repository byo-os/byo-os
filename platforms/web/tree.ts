// The objects that a compositor draws, as elements. What they look like is up to the same rules as in Bevy: classes.ts
// has those of tailwind.rs, layout.ts what the props say. What a button is, only native.ts knows.
interface Item {
    type: string;
    id: string;
    props: Props;
    el: HTMLElement;
    parent?: Item;
    children: Item[];
    events: Map<string, Subscription>;
    /** What `!resize` has said */
    size?: number[];
    /** And `!fit` */
    fit?: number[];
    edit?: Edit;
    native?: Native;
    /** What is around a window */
    frame?: Frame;
}
interface Subscription {
    capture: boolean;
    bubble: boolean;
    passive: boolean;
    verbose: boolean;
    forward?: string;
}

function subscriptions(value: Prop) {
    const all = new Map<string, Subscription>();
    if (typeof value !== "string") return all;
    for (const entry of value.split(",")) {
        const [kind, ...words] = entry.trim().split(/\s+/);
        if (!kind) continue;
        const capture = words.includes("capture");
        all.set(kind, {
            capture,
            bubble: !capture || words.includes("bubble"),
            passive: words.includes("passive"),
            verbose: words.includes("verbose"),
            forward: words.map((w) => /^forward\((.+)\)$/.exec(w)?.[1]).find(Boolean),
        });
    }
    return all;
}

/** A spring with this stiffness and damping, and a mass of 1, as an easing of CSS */
function springEasing(stiffness: number, damping: number) {
    const w = Math.sqrt(stiffness), z = damping / (2 * w);
    const at = (t: number) => {
        if (z >= 1) return 1 - Math.exp(-w * t) * (1 + w * t);
        const d = w * Math.sqrt(1 - z * z);
        return 1 - Math.exp(-z * w * t) * (Math.cos(d * t) + ((z * w) / d) * Math.sin(d * t));
    };
    const duration = Math.min(2, 7 / (Math.min(z, 1) * w));
    const points = Array.from({ length: 33 }, (_, i) => (i === 32 ? 1 : at((duration * i) / 32)).toFixed(4));
    return `${Math.round(duration * 1000)}ms linear(${points.join(",")})`;
}

function transitions(value: Prop) {
    if (typeof value !== "string") return "";
    const all = new Map<string, string>();
    for (const part of value.split(/,(?![^(]*\))/)) {
        const [, name, how] = /^\s*([a-z-]+)\s+(.+?)\s*$/.exec(part) ?? [];
        if (!name) continue;
        // One property of CSS has all of these. The first one says how it moves.
        const property = /^(translate|scale|rotate)(-[xyz]|-start)?$/.test(name) ? "transform" : places[name] ?? name;
        const spring = /^(?:physics-)?spring\(\s*([\d.]+)\s*,\s*([\d.]+)\s*\)$/.exec(how);
        const time = /^\d+(?:\.\d+)?m?s(?: (?:linear|ease|ease-in|ease-out|ease-in-out))?(?: \d+(?:\.\d+)?m?s)?$/.test(how) && how;
        const timing = spring ? springEasing(Number(spring[1]), Number(spring[2])) : time;
        if (timing && !all.has(property)) all.set(property, `${property} ${timing}`);
    }
    return [...all.values()].join(",");
}

// What a screen reader says comes from whoever draws something, as props with the names of ARIA.
const nativeRoles: Record<string, string> = { button: "button" };
const ariaName = /^aria-[a-z]+$/;

function accessibility(el: HTMLElement, props: Props) {
    const role = typeof props.role === "string" && /^[a-z]+$/.test(props.role) ? props.role : "";
    if (role && el.localName !== nativeRoles[role]) el.setAttribute("role", role);
    else el.removeAttribute("role");
    for (const name of el.getAttributeNames())
        if (ariaName.test(name) && props[name] === undefined) el.removeAttribute(name);
    for (const [name, value] of Object.entries(props))
        if (ariaName.test(name)) el.setAttribute(name, String(value));
}

interface TreeHost {
    /** Once it is drawn, but not yet in the page */
    made(item: Item): void;
    gone(item: Item): void;
    /** Before it is drawn */
    frame(item: Item): Frame;
}

/** Such objects say something else with props like `width` than a view. */
const isNative = (type: string) => type === "native" || type === "native-window";
/** The content of a window is all that is in it. */
const windowClass = "w-full flex-1 min-h-0 flex flex-col overflow-hidden ";

function objectTree(root: HTMLElement, icon: IconService, host: TreeHost) {
    const items = new Map<string, Item>();
    const elements = new WeakMap<Element, Item>();
    const top: Item[] = [];
    const safe = safeLayout(root), corners = cornerLayout(root);
    const still = matchMedia("(prefers-reduced-motion: reduce)");

    function element(type: string, props: Props) {
        const tag = type === "view" && typeof props.role === "string" ? nativeRoles[props.role] : undefined;
        const el = document.createElement(tag ?? "div");
        if (el instanceof HTMLButtonElement) el.type = "button";
        // The compositor says where Tab goes.
        el.tabIndex = -1;
        if (!props.focusable && !tag) el.removeAttribute("tabindex");
        el.dataset.kind = type;
        return el;
    }

    /** From right to left or not, for it and what is inside, see services/localization/LOCALIZATION.md */
    function direct(el: HTMLElement, classes: string) {
        const way = /(?:^|\s)dir-(auto|ltr|rtl)(?=\s|$)/.exec(classes)?.[1];
        el.toggleAttribute("data-dir-auto", way === "auto");
        if (way) el.dir = way === "auto" ? root.dataset.dir ?? "ltr" : way;
        else el.removeAttribute("dir");
    }

    function draw(item: Item) {
        const { props, type } = item;
        const wanted = type === "view" ? nativeRoles[String(props.role)] ?? "div" : "div";
        if (item.el.localName !== wanted) {
            const el = element(type, props);
            el.append(...item.el.childNodes);
            item.el.replaceWith(el);
            item.el = el;
        }
        const el = item.el;
        elements.set(el, item);
        el.id = item.id;
        el.style.cssText = "";
        applyClasses(el, (type === "native-window" ? windowClass : "") + words(props.class));
        direct(el, words(props.class));
        if (props.focusable !== undefined) el.tabIndex = -1;
        else if (el.localName === "div") el.removeAttribute("tabindex");
        // The widget says these itself.
        if (!isNative(type)) accessibility(el, props);
        if (type === "text") {
            renderLabel(el, props);
        } else if (!isNative(type)) {
            compositorLayout(el, props);
            el.style.position = "";
            compositorPaint(el.style, props);
            if (el.style.boxShadow) el.style.boxShadow = asLight(el.style.boxShadow);
            if (!still.matches) el.style.transition = transitions(props.transition);
        }
        // Siblings are sorted by it, for where they are and for which is on top. `order` does nothing for what is absolute.
        const order = layoutNumber(props.order);
        el.style.order = el.style.zIndex = order === undefined ? "" : String(Math.round(order));
        if (type === "icon") {
            const size = layoutNumber(props.size) ?? 16;
            el.style.width = el.style.height = size + "px";
            el.style.flexShrink = "0";
            const old = el.querySelector(":scope > .byo-icon"), name = words(props.name);
            if (!old || el.dataset.name !== name) {
                old?.remove();
                // What is inside otherwise is only for when there is no such icon.
                el.prepend(icon(name));
                el.dataset.name = name;
            }
        }
        safe.update(el, props);
        corners.update(el, props);
        item.events = subscriptions(props.events);
        item.native?.update(props);
        item.frame?.update(props);
    }
    const placed = (item: Item) => item.frame?.outer ?? item.el;

    function forget(item: Item) {
        for (const child of item.children) forget(child);
        safe.remove(item.el);
        corners.remove(item.el);
        items.delete(item.id);
        item.frame?.close();
        host.gone(item);
    }
    function detach(item: Item) {
        const list = item.parent?.children ?? top;
        const at = list.indexOf(item);
        if (at >= 0) list.splice(at, 1);
        item.parent = undefined;
    }
    function destroy(item: Item) {
        detach(item);
        placed(item).remove();
        forget(item);
    }

    // Those that are mentioned end up in that order, see AGENTS.md. New ones go after the one before them.
    function arrange(parent: Item, mentioned: Item[], known: Set<Item>) {
        const list = parent.children;
        const places = mentioned.filter((i) => known.has(i)).map((i) => list.indexOf(i)).sort((a, b) => a - b);
        let next = 0;
        for (const item of mentioned) if (known.has(item)) list[places[next++]] = item;
        const isPlaced = new Set(known);
        mentioned.forEach((item, i) => {
            if (isPlaced.has(item)) return;
            const before = mentioned[i - 1], after = mentioned.slice(i).find((m) => isPlaced.has(m));
            const at = before ? list.indexOf(before) + 1 : after ? list.indexOf(after) : list.length;
            list.splice(at, 0, item);
            item.parent = parent;
            isPlaced.add(item);
        });
        let el = parent.el.firstElementChild;
        for (const item of list) {
            const own = placed(item);
            if (own === el) el = el.nextElementSibling;
            else parent.el.insertBefore(own, el);
        }
    }

    function patched(old: Props, given: Given): Props {
        const props = { ...old };
        for (const [key, value] of given) {
            if (value === null) delete props[key];
            else props[key] = value;
        }
        return props;
    }
    const isSame = (a: Props, b: Props) => {
        const keys = Object.keys(a);
        return keys.length === Object.keys(b).length && keys.every((k) => a[k] === b[k]);
    };

    const scrolls = new Map<Item, Props>();
    function apply(commands: Command[], parent?: Item) {
        const mentioned: Item[] = [];
        const known = new Set(parent?.children);
        for (const command of commands) {
            const { op, type, id } = command;
            let item = items.get(id);
            if (op === "-") {
                if (item) {
                    destroy(item);
                    known.delete(item);
                }
                continue;
            }
            const before = item?.props;
            if (op === "+") {
                if (item && item.type !== type) {
                    destroy(item);
                    known.delete(item);
                    item = undefined;
                }
                const props = patched({}, command.props);
                if (!item) {
                    item = { type, id, props, el: element(type, props), children: [], events: new Map() };
                    items.set(id, item);
                    if (type === "native-window") item.frame = host.frame(item);
                    draw(item);
                    host.made(item);
                    if (!parent) {
                        top.push(item);
                        root.append(placed(item));
                    }
                } else if (!isSame(item.props, props)) {
                    item.props = props;
                    draw(item);
                }
            } else if (item) {
                const props = patched(item.props, command.props);
                if (!isSame(item.props, props)) {
                    item.props = props;
                    draw(item);
                }
            } else continue;
            for (const key of ["scroll-x", "scroll-y"])
                if (item.props[key] !== undefined && item.props[key] !== before?.[key]) scrolls.set(item, item.props);
            if (!before && (item.props["default-scroll-x"] || item.props["default-scroll-y"])) scrolls.set(item, item.props);
            // `@` in a block only orders those that are there.
            if (parent && !mentioned.includes(item) && (op === "+" || item.parent === parent)) {
                if (item.parent !== parent && !known.has(item)) detach(item);
                mentioned.push(item);
            }
            if (command.children) apply(command.children, item);
        }
        if (parent && mentioned.length) arrange(parent, mentioned, known);
    }

    return {
        items,
        /** The object that an element belongs to */
        of(el: Element | null | undefined): Item | undefined {
            for (let at = el; at && at !== root; at = at.parentElement) {
                const item = elements.get(at);
                if (item) return item;
            }
            return undefined;
        },
        apply(commands: Command[]) {
            apply(commands);
            safe.resolve();
            corners.schedule();
            for (const [item, props] of scrolls) {
                const at = (axis: string) => layoutNumber(props["scroll-" + axis]) ?? layoutNumber(props["default-scroll-" + axis]);
                const [x, y] = [at("x"), at("y")];
                if (x !== undefined) item.el.scrollLeft = x;
                if (y !== undefined) item.el.scrollTop = y;
            }
            scrolls.clear();
        },
    };
}

/** The compositor mixes colors as light, and browsers mix their numbers, so the same shadow would be much darker here. This
 *  is exact for black on anything, but only for one opacity, so it is for the middle of the shadow. */
function asLight(shadows: string) {
    return shadows.replace(/rgba\(0, 0, 0, ([\d.]+)\)/g, (_, alpha) => {
        const half = Number(alpha) / 2;
        return `rgba(0, 0, 0, ${(2 * (1 - (1 - half) ** (1 / 2.2))).toFixed(3)})`;
    });
}
