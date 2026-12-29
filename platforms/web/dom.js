// One mount owns its children. Protocol IDs are local keys, never selectors.
function renderer(root, press, closeDialog) {
    const elements = new Map();
    const tags = new Map([
        ["app-window", "section"], ["text", "span"], ["button", "button"],
        ["view", "div"], ["layer", "div"],
    ]);

    function update({ id, kind, props, handle }) {
        let el = elements.get(id);
        const tag = kind === "app-window" && props.parent ? "dialog" : tags.get(kind) ?? "div";
        if (el?.dataset.kind !== kind || el.localName !== tag) {
            const next = document.createElement(tag);
            next.dataset.kind = kind;
            next.dataset.id = id;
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
        if (kind === "button") {
            el.type = "button";
            el.disabled = "disabled" in props;
            el.textContent = props.label ?? "";
            el.onclick = () => press(handle);
            if ("selected" in props || el.hasAttribute("aria-pressed")) {
                el.setAttribute("aria-pressed", String("selected" in props));
            }
        } else if (kind === "text") {
            el.textContent = props.content ?? "";
        } else if (kind === "app-window") {
            el.setAttribute("aria-label", props.title ?? "");
            if (tag === "dialog") {
                el.oncancel = event => {
                    event.preventDefault();
                    closeDialog(handle);
                };
            }
        }
    }

    return ({nodes, removed}) => {
        for (const id of removed) {
            const el = elements.get(id);
            if (el instanceof HTMLDialogElement && el.open) el.close();
            el?.remove();
            elements.delete(id);
        }
        // A batch is unordered. Allocate everything before linking children.
        for (const node of nodes) update(node);
        for (const {id, parent, children} of nodes) {
            const el = elements.get(id);
            if (parent === null && el.parentNode !== root) root.append(el);
            else if (parent !== null && el.parentNode !== elements.get(parent)) el.remove();
            const wanted = new Set(children);
            for (const child of Array.from(el.children)) {
                if (!wanted.has(child.dataset.id)) child.remove();
            }
        }
        for (const {id, children} of nodes) {
            const el = elements.get(id);
            children.forEach((key, i) => {
                const child = elements.get(key);
                if (el.children[i] !== child) el.insertBefore(child, el.children[i] ?? null);
            });
        }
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

async function mount(root, wasm) {
    const decoder = new TextDecoder();
    const apply = renderer(root, handle => instance.exports.press(handle), handle => instance.exports.close_dialog(handle));
    const {instance} = await WebAssembly.instantiate(wasm, {
        byo: {
            commit(ptr, size) {
                const bytes = new Uint8Array(instance.exports.memory.buffer, ptr, size);
                apply(JSON.parse(decoder.decode(bytes)));
            },
        },
    });
    instance.exports.main(0, 0);
}
