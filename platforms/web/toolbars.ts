// One per mount. The guest owns the controls and their IDs. Overflow actions
// invoke the originals so a press still goes through the live runtime handle.
function toolbarManager(root: HTMLElement, icon: IconService, elements: Map<string, HostElement>) {
    const info = new WeakMap<HTMLElement, Props>();
    const bars = new Map<HTMLElement, HTMLButtonElement>();
    const anchors = new WeakMap<HTMLElement, DOMRect>();
    const roles = new Set(["toolbar-item", "toolbar-space", "toolbar-separator", "button", "button-group"]);
    const get = (el: HTMLElement): Props => info.get(el) ?? {};
    type Preference = { key: string; hidden: boolean };
    const saved = new Map<string, Preference[]>();
    const storage = (name: string) => (root.dataset.storage || "byo.web") + ".toolbar." + name;
    function preferences(name: string) {
        if (!name) return [];
        if (!saved.has(name)) {
            let items: Preference[] = [];
            try {
                const raw: unknown = JSON.parse(localStorage.getItem(storage(name)) || "[]");
                if (Array.isArray(raw))
                    items = raw.filter(
                        (item) => typeof item?.key === "string" && typeof item.hidden === "boolean",
                    );
            } catch {}
            saved.set(name, items);
        }
        return saved.get(name)!;
    }
    function entries(bar: HTMLElement) {
        const prefs = preferences(get(bar).name ?? "");
        const seen = new Map<string, number>();
        const items = hostChildren(bar)
            .filter((el) => roles.has(el.dataset.kind ?? ""))
            .map((el) => {
                const props = get(el);
                const kind = el.dataset.kind!;
                const space = kind === "toolbar-space",
                    separator = kind === "toolbar-separator";
                const fallback = space
                    ? flag(props.flexible)
                        ? "Flexible Space"
                        : "Space"
                    : separator
                      ? "Separator"
                      : el.dataset.id!;
                const name = props.name || fallback;
                const occurrence = seen.get(name) ?? 0;
                seen.set(name, occurrence + 1);
                const key = JSON.stringify([name, occurrence]);
                const index = prefs.findIndex((p) => p.key === key);
                const always = flag(props.always);
                const hidden = index < 0 || always ? flag(props.hidden) : prefs[index].hidden;
                const label = props.label || el.dataset.label || name;
                return {
                    el,
                    key,
                    label,
                    kind,
                    props,
                    always,
                    hidden,
                    index,
                    priority: layoutNumber(props.priority) ?? 0,
                };
            });
        // A new app command keeps its insertion point in a customized bar.
        const ordered = items.filter((i) => i.index >= 0).sort((a, b) => a.index - b.index);
        return items.map((i) => (i.index < 0 ? i : ordered.shift()!));
    }

    let open: HTMLElement | undefined;
    function close() {
        if (!open) return;
        open.hidePopover();
        open.remove();
        open = undefined;
    }
    function overflow(bar: HTMLElement, more: HTMLButtonElement) {
        if (open) close();
        const panel = document.createElement("div");
        panel.className = "byo-overflow";
        panel.popover = "auto";
        panel.setAttribute("role", "menu");
        panel.setAttribute("aria-label", "More");
        const rows: HTMLButtonElement[] = [];
        for (const item of entries(bar)) {
            if (!item.el.hasAttribute("data-overflowed")) continue;
            const group = item.kind === "button-group";
            const buttons = group
                ? item.el.querySelectorAll<HTMLButtonElement>(":scope > button")
                : [item.el as HTMLButtonElement];
            const section = document.createElement("div");
            if (group) {
                section.setAttribute("role", "group");
                section.setAttribute("aria-label", item.label);
            }
            for (const button of buttons) {
                if (button.hidden) continue;
                const p = get(button);
                const row = document.createElement("button");
                row.type = "button";
                row.disabled = button.disabled;
                row.setAttribute("role", "menuitem");
                const name = p.label || button.dataset.label || item.label;
                row.setAttribute("aria-label", String(p["aria-label"] || name));
                if (p.icon) row.append(icon(p.icon, p));
                row.append(name);
                if (flag(p.selected) || flag(p.pressed)) {
                    const check = document.createElement("span");
                    check.textContent = "✓";
                    row.append(check);
                }
                row.onclick = () => {
                    anchors.set(button, row.getBoundingClientRect());
                    close();
                    more.focus({ preventScroll: true });
                    button.click();
                };
                rows.push(row);
                section.append(row);
            }
            if (section.childElementCount) panel.append(section);
        }
        panel.onkeydown = (e) => {
            if (e.key === "Escape") {
                e.preventDefault();
                close();
                more.focus();
                return;
            }
            const enabled = rows.filter((b) => !b.disabled);
            if (!enabled.length || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
            e.preventDefault();
            const i = enabled.indexOf(document.activeElement as HTMLButtonElement);
            const next =
                e.key === "Home"
                    ? 0
                    : e.key === "End"
                      ? enabled.length - 1
                      : i + (e.key === "ArrowUp" ? -1 : 1);
            enabled[(next + enabled.length) % enabled.length].focus();
        };
        panel.ontoggle = (event) => {
            if (event.newState === "closed") {
                if (open === panel) open = undefined;
                panel.remove();
                more.setAttribute("aria-expanded", "false");
            }
        };
        open = panel;
        root.append(panel);
        panel.showPopover();
        more.setAttribute("aria-expanded", "true");
        placePopup(panel, more.getBoundingClientRect());
        rows.find((row) => !row.disabled)?.focus({ preventScroll: true });
    }

    function fit(bar: HTMLElement) {
        const more = bars.get(bar);
        if (!more || !bar.isConnected) return;
        const items = entries(bar);
        const mobile =
            root.dataset.screen === "phone" || (root.dataset.screen !== "desktop" && root.clientWidth < 600);
        bar.toggleAttribute("data-bottom", mobile && get(bar).place === "bottom");
        more.hidden = true;
        bar.removeAttribute("data-tight");
        for (const [index, item] of items.entries()) {
            const { el, props } = item;
            el.hidden = item.hidden;
            el.style.order = String(index);
            el.removeAttribute("data-overflowed");
            if (item.kind === "toolbar-item" && flag(props.flexible))
                el.style.minWidth =
                    Math.max(0, layoutNumber(props["min-width"]) ?? (mobile ? 120 : 48)) + "px";
        }
        if (!bar.clientWidth) return;
        const css = getComputedStyle(bar);
        const available = bar.clientWidth - parseFloat(css.paddingLeft) - parseFloat(css.paddingRight);
        const gap = parseFloat(css.columnGap) || 0;
        function fits() {
            const visible = hostChildren(bar).filter((el) => el.getClientRects().length);
            const used = visible.reduce((sum, el) => sum + el.getBoundingClientRect().width, 0);
            return used + Math.max(0, visible.length - 1) * gap <= available + 0.5;
        }
        if (!fits()) {
            const candidates = items.filter(
                (item) =>
                    !item.hidden &&
                    !item.always &&
                    !item.el.contains(document.activeElement) &&
                    (item.kind === "button" || item.kind === "button-group" || item.kind === "toolbar-item"),
            );
            candidates.reverse().sort((a, b) => a.priority - b.priority);
            for (const item of candidates) {
                if (fits()) break;
                if (!item.el.getClientRects().length) continue;
                item.el.setAttribute("data-overflowed", "");
                if (item.kind !== "toolbar-item") more.hidden = false;
            }
            if (!fits()) bar.setAttribute("data-tight", "");
        }
        const buttons = items.flatMap(({ el, kind }) =>
            kind === "button"
                ? [el as HTMLButtonElement]
                : kind === "button-group"
                  ? [...el.querySelectorAll<HTMLButtonElement>(":scope > button")]
                  : [],
        );
        buttons.push(more);
        const active = buttons.filter((b) => !b.disabled && b.getClientRects().length);
        const stop = active.find((b) => b === document.activeElement) ?? active[0];
        for (const b of buttons) b.tabIndex = b === stop ? 0 : -1;
        bar.onkeydown = (e) => {
            const i = active.indexOf(e.target as HTMLButtonElement);
            if (i < 0 || !["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) return;
            e.preventDefault();
            const next =
                e.key === "Home"
                    ? 0
                    : e.key === "End"
                      ? active.length - 1
                      : i + (e.key === "ArrowLeft" ? -1 : 1);
            const dest = active[(next + active.length) % active.length];
            for (const button of active) button.tabIndex = button === dest ? 0 : -1;
            dest.focus();
        };
    }
    function customize(bar: HTMLElement) {
        const name = get(bar).name;
        if (!name || !bars.has(bar)) return;
        const windowId = get(bar).window;
        const frame = windowId ? elements.get(windowId) : undefined;
        const dialog = document.createElement("dialog");
        dialog.setAttribute("aria-label", "Customize toolbar");
        const title = document.createElement("h3");
        title.textContent = "Customize Toolbar";
        const list = document.createElement("div");
        dialog.append(title, list);
        let items = entries(bar);
        function save() {
            const prefs = items.map(({ key, hidden }) => ({ key, hidden }));
            saved.set(name!, prefs);
            try {
                localStorage.setItem(storage(name!), JSON.stringify(prefs));
            } catch {}
            for (const other of bars.keys()) if (get(other).name === name) fit(other);
        }
        function move(from: number, to: number) {
            if (from === to || to < 0 || to >= items.length) return;
            items.splice(to, 0, items.splice(from, 1)[0]);
            save();
            draw();
            list.children[to].querySelector("input")?.focus();
        }
        let drag = -1;
        function draw() {
            list.replaceChildren();
            for (const [i, item] of items.entries()) {
                const row = document.createElement("div");
                row.draggable = true;
                row.ondragstart = () => {
                    drag = i;
                };
                row.ondragover = (e) => e.preventDefault();
                row.ondrop = (e) => {
                    e.preventDefault();
                    if (drag >= 0) move(drag, i);
                };
                row.ondragend = () => {
                    drag = -1;
                };
                const check = document.createElement("input");
                check.type = "checkbox";
                check.checked = !item.hidden;
                check.disabled = item.always;
                check.setAttribute("aria-label", item.label);
                check.onchange = () => {
                    item.hidden = !check.checked;
                    save();
                };
                check.onkeydown = (e) => {
                    if (e.key === "Enter") {
                        e.preventDefault();
                        check.click();
                    }
                    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
                        e.preventDefault();
                        move(i, i + (e.key === "ArrowUp" ? -1 : 1));
                    }
                };
                const label = document.createElement("label");
                label.append(check);
                if (item.props.icon) label.append(icon(item.props.icon, item.props));
                const sample = document.createElement("span");
                sample.textContent = String(item.props.sample || item.label);
                sample.toggleAttribute("data-field", flag(item.props.field));
                label.append(sample);
                row.append(label);
                for (const step of [-1, 1]) {
                    const btn = document.createElement("button");
                    btn.textContent = step < 0 ? "↑" : "↓";
                    btn.setAttribute("aria-label", "Move " + item.label + (step < 0 ? " Up" : " Down"));
                    btn.disabled = !items[i + step];
                    btn.onclick = () => move(i, i + step);
                    row.append(btn);
                }
                list.append(row);
            }
        }
        draw();
        const reset = document.createElement("button");
        reset.textContent = "Restore Defaults";
        reset.onclick = () => {
            saved.set(name, []);
            try {
                localStorage.removeItem(storage(name));
            } catch {}
            items = entries(bar);
            draw();
            for (const other of bars.keys()) if (get(other).name === name) fit(other);
        };
        const done = document.createElement("button");
        done.textContent = "Done";
        done.onclick = () => dialog.close();
        dialog.onclose = () => dialog.remove();
        dialog.append(reset, done);
        (frame ?? root).append(dialog);
        dialog.showModal();
    }
    const resize = new ResizeObserver((changes) => {
        for (const change of changes) fit(change.target as HTMLElement);
    });
    const icons = new MutationObserver((changes) => {
        const affected = new Set<HTMLElement>();
        for (const change of changes) {
            const bar = (change.target as Element).closest<HTMLElement>("[data-kind=toolbar]");
            if (bar) affected.add(bar);
        }
        for (const bar of affected) fit(bar);
    });
    icons.observe(root, { subtree: true, attributes: true, attributeFilter: ["data-icon"] });
    function update(el: HTMLElement, { kind, props }: RenderNode) {
        if (!roles.has(kind) && kind !== "toolbar") return;
        info.set(el, props);
        if (kind !== "toolbar") return;
        el.setAttribute("role", "toolbar");
        el.toggleAttribute("data-solid", flag(props.solid));
        el.oncontextmenu = props.name
            ? (e) => {
                  if ((e.target as Element).closest("input,textarea,[contenteditable]")) return;
                  e.preventDefault();
                  customize(el);
              }
            : null;
        if (bars.has(el)) return;
        const more = document.createElement("button");
        more.type = "button";
        more.className = "byo-more";
        more.setAttribute("aria-label", "More");
        more.setAttribute("aria-haspopup", "menu");
        more.setAttribute("aria-expanded", "false");
        more.textContent = "•••";
        more.onclick = () => overflow(el, more);
        more.hidden = true;
        bars.set(el, more);
        el.append(more);
        resize.observe(el);
    }
    function remove(el: HTMLElement) {
        if (bars.delete(el)) {
            resize.unobserve(el);
            close();
        }
        info.delete(el);
    }
    return {
        update,
        remove,
        customize,
        fit,
        fitAll: () => {
            for (const bar of bars.keys()) fit(bar);
        },
        anchor: (el: HTMLElement) =>
            el.getClientRects().length ? el.getBoundingClientRect() : anchors.get(el),
    };
}

function placePopup(panel: HTMLElement, anchor: DOMRect) {
    const above = anchor.top,
        below = innerHeight - anchor.bottom;
    const y = below < panel.offsetHeight && above > below ? anchor.top - panel.offsetHeight : anchor.bottom;
    panel.style.left = Math.max(0, Math.min(anchor.left, innerWidth - panel.offsetWidth)) + "px";
    panel.style.top = Math.max(0, Math.min(y, innerHeight - panel.offsetHeight)) + "px";
}
