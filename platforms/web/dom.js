// One mount owns its children. Protocol IDs are local keys, never selectors.
function renderer(root, send) {
    const elements = new Map();
    const layouts = new Map();
    const observer = new ResizeObserver(entries => {
        for (const {target} of entries) layouts.get(target)?.();
    });
    const tags = new Map([
        ["app-window", "section"], ["text", "span"], ["button", "button"],
        ["menu", "details"], ["menu-item", "button"], ["toolbar", "div"],
        ["text-field", "input"], ["slider", "input"], ["checkbox", "label"],
        ["view", "div"], ["layer", "div"],
    ]);

    function update({ id, kind, props, handle, navigation }) {
        let el = elements.get(id);
        const tag = kind === "app-window" && props.parent ? "dialog" : tags.get(kind) ?? "div";
        if (el?.dataset.kind !== kind || el.localName !== tag) {
            const next = document.createElement(tag);
            next.dataset.kind = kind;
            next.dataset.id = id;
            if (layouts.delete(el)) observer.unobserve(el);
            el?.replaceWith(next);
            elements.set(id, next);
            el = next;
        }
        el.className = props.class ?? "";
        // Only accept numeric spacing utilities. Never copy arbitrary CSS or HTML.
        el.style.cssText = "";
        for (const token of el.classList) {
            const match = /^(gap|p|w|h)-(\d+(?:\.\d+)?)$/.exec(token);
            if (match) {
                const key = {gap:"gap", p:"padding", w:"width", h:"height"}[match[1]];
                el.style[key] = Number(match[2]) * 4 + "px";
            }
        }
        const disabled = "disabled" in props && !["false", "0"].includes(props.disabled);
        if (navigation) {
            if (!el.firstChild) {
                const back = document.createElement("button");
                back.textContent = "‹  Back";
                back.setAttribute("aria-label", "Back");
                el.append(back, document.createElement("div"));
                observer.observe(el);
            }
            const back = el.firstChild;
            back.onclick = () => send(handle, 5);
            el.onkeydown = e => {
                if (!back.hidden && e.ctrlKey && e.key === "[") {
                    e.stopPropagation();
                    e.preventDefault();
                    back.click();
                }
            };
            layouts.set(el, () => {
                const panes = el.clientWidth >= navigation.split ? navigation.wide : navigation.compact;
                const active = document.activeElement;
                const inside = el.contains(active);
                back.hidden = !panes.back;
                for (const child of el.lastChild.children) {
                    const side = child.dataset.id === navigation.sidebar;
                    child.toggleAttribute("data-sidebar", side);
                    child.hidden = !(side ? panes.sidebar : panes.content);
                }
                if (inside && active.closest("[hidden]")) {
                    const target = back.hidden
                        ? el.querySelector("div > [data-sidebar]:not([hidden]) button:enabled")
                        : back;
                    target?.focus({preventScroll:true});
                }
            });
        } else if (kind === "menu") {
            if (!el.firstChild) el.append(document.createElement("summary"), document.createElement("div"));
            el.firstChild.textContent = props.label ?? "Menu";
            el.onkeydown = e => {
                if (e.key === "Escape") { el.open = false; el.firstChild.focus(); }
            };
            el.onfocusout = e => {
                if (e.relatedTarget && !el.contains(e.relatedTarget)) el.open = false;
            };
        } else if (kind === "toolbar") {
            el.setAttribute("role", "toolbar");
        } else if (kind === "toolbar-space" && props.flexible) {
            el.style.flex = "1";
        } else if (kind === "checkbox") {
            if (!el.firstChild) {
                const input = document.createElement("input");
                input.type = "checkbox";
                el.append(input, document.createTextNode(""));
            }
            const input = el.firstChild;
            input.checked = props.checked === true || props.checked === "true";
            input.indeterminate = props.checked === "mixed";
            input.disabled = disabled;
            input.onchange = () => send(handle, 3, String(input.checked));
            el.lastChild.nodeValue = props.label ?? "";
        } else if (kind === "text-field" || kind === "slider") {
            const slider = kind === "slider";
            el.type = slider ? "range" : "text";
            el.disabled = disabled;
            el.setAttribute("aria-label", props.label ?? props.placeholder ?? id);
            el.placeholder = props.placeholder ?? "";
            if (slider) {
                el.min = props.min ?? 0;
                el.max = props.max ?? 100;
                el.step = props.step ?? 1;
            }
            if (props.value !== undefined && el.value !== props.value) el.value = props.value;
            el.oninput = () => send(handle, 2, el.value);
            el.onchange = () => send(handle, 3, el.value);
            el.onkeydown = e => {
                if (!slider && e.key === "Enter" && !e.isComposing) {
                    e.preventDefault();
                    send(handle, 4, el.value);
                }
            };
        } else if (kind === "button" || kind === "menu-item") {
            el.type = "button";
            el.disabled = disabled;
            el.toggleAttribute("data-primary", Boolean(props.primary));
            el.textContent = props.label ?? "";
            el.onclick = () => {
                const menu = el.closest("details");
                if (menu) { menu.open = false; menu.firstChild.focus(); }
                send(handle, 0);
            };
            if ("selected" in props || el.hasAttribute("aria-pressed")) {
                el.setAttribute("aria-pressed", String("selected" in props));
            }
        } else if (kind === "text") {
            el.textContent = props.content ?? "";
            const size = Number(props["font-size"]);
            if (Number.isFinite(size)) el.style.fontSize = Math.min(512, Math.max(1, size)) + "px";
        } else if (kind === "app-window") {
            el.setAttribute("aria-label", props.title ?? "");
            if (tag === "dialog") {
                el.oncancel = event => {
                    event.preventDefault();
                    send(handle, 1);
                };
            }
        }
    }

    function container(id) {
        const el = elements.get(id);
        return el?.localName === "details" || layouts.has(el) ? el.lastChild : el;
    }

    return ({nodes, removed}) => {
        for (const id of removed) {
            const el = elements.get(id);
            if (el instanceof HTMLDialogElement && el.open) el.close();
            if (layouts.delete(el)) observer.unobserve(el);
            el?.remove();
            elements.delete(id);
        }
        // A batch is unordered. Allocate everything before linking children.
        for (const node of nodes) update(node);
        for (const {id, parent, children} of nodes) {
            const el = elements.get(id);
            if (parent === null && el.parentNode !== root) root.append(el);
            else if (parent !== null && el.parentNode !== container(parent)) el.remove();
            const wanted = new Set(children);
            for (const child of Array.from(container(id).children)) {
                if (child.dataset.id !== undefined && !wanted.has(child.dataset.id)) child.remove();
            }
        }
        for (const {id, children} of nodes) {
            const el = container(id);
            children.forEach((key, i) => {
                const child = elements.get(key);
                if (el.children[i] !== child) el.insertBefore(child, el.children[i] ?? null);
            });
        }
        for (const layout of layouts.values()) layout();
        // Mount all the content before letting the browser choose initial focus.
        for (const {id, props} of nodes) {
            const el = elements.get(id);
            if (el instanceof HTMLDialogElement && !el.open) {
                if ("sheet" in props || "modal" in props) el.showModal();
                else el.show();
            }
        }
    };
}

// One opt-in route owner per document. Restoring history is synchronous
// through the WASM adapter, so its resulting commit must not push again.
function routeHistory(send) {
    let current;
    let restoring = false;
    let ready = false;
    const read = () => {
        try { return decodeURIComponent(location.hash.slice(1)); }
        catch { return ""; }
    };
    const url = route => "#" + encodeURIComponent(route).replaceAll("%2F", "/");
    function restore(initial = false) {
        if (!current) return;
        const route = read() || (initial ? current.route : "/");
        if (current.route !== route) {
            restoring = true;
            try { send(current.handle, 6, route); }
            finally { restoring = false; }
        }
        // Canonicalize unknown routes and initial deep links in place.
        const stack = history.state?.byoRoutes;
        if (!Array.isArray(stack) || stack.at(-1) !== current.route || read() !== current.route) {
            history.replaceState({...history.state, byoRoutes:[current.route]}, "", url(current.route));
        }
    }
    return {
        start() {
            ready = true;
            restore(true);
            window.addEventListener("popstate", () => restore());
        },
        commit({nodes, removed}, back) {
            if (current && removed.includes(current.id)) current = undefined;
            for (const {id, navigation, handle, props} of nodes) {
                if (id === current?.id && typeof props.route !== "string") current = undefined;
                if (!navigation || typeof props.route !== "string") continue;
                const previous = current;
                current = {id, handle, route:props.route};
                if (!ready || restoring || previous?.route === current.route) continue;
                const stack = Array.isArray(history.state?.byoRoutes) ? history.state.byoRoutes : [];
                if (back) {
                    const index = stack.lastIndexOf(current.route);
                    if (index >= 0 && index < stack.length - 1) history.go(index + 1 - stack.length);
                    else history.replaceState({...history.state, byoRoutes:[current.route]}, "", url(current.route));
                } else {
                    history.pushState({byoRoutes:[...stack.slice(-49), current.route]}, "", url(current.route));
                }
            }
        },
    };
}

async function mount(root, wasm) {
    const decoder = new TextDecoder();
    const encoder = new TextEncoder();
    let back = false;
    function send(handle, code, value) {
        if (value !== undefined) {
            const bytes = encoder.encode(value);
            const offset = instance.exports.input_buffer(bytes.length);
            new Uint8Array(instance.exports.memory.buffer, offset, bytes.length).set(bytes);
        }
        back = code === 5;
        try { instance.exports.control(handle, code); }
        finally { back = false; }
    }
    const routes = routeHistory(send);
    const apply = renderer(root, send);
    const {instance} = await WebAssembly.instantiate(wasm, {
        byo: {
            commit(ptr, size) {
                const bytes = new Uint8Array(instance.exports.memory.buffer, ptr, size);
                const batch = JSON.parse(decoder.decode(bytes));
                apply(batch);
                routes.commit(batch, back);
            },
        },
    });
    instance.exports.main(0, 0);
    routes.start();
}
