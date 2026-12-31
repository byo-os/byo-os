// Keep pointer movement local to the host, as in services/controls/src/sidebars.rs.
function sidebarSizer(root: HTMLElement, el: HTMLElement, deck: HTMLElement, refresh: () => void) {
    const grip = document.createElement("span");
    grip.className = "byo-divider";
    grip.setAttribute("role","separator");
    grip.setAttribute("aria-orientation","vertical");
    grip.setAttribute("aria-label","Sidebar width");
    grip.tabIndex = 0;
    grip.hidden = true;
    deck.append(grip);
    let key = "", saved: number|undefined, told: boolean|undefined;
    let min = 0, max = 0, width = 0, direction = 1;
    let drag: {id:number, x:number, initial:number, wanted:number}|undefined;
    function remember(value?: number) {
        saved = value;
        if (!key) return;
        try {
            if (value === undefined) localStorage.removeItem(key);
            else localStorage.setItem(key,String(value));
        } catch { /* Storage can be disabled for embedded pages. */ }
    }
    function cancel() {
        const id = drag?.id;
        drag = undefined;
        if (id !== undefined && grip.hasPointerCapture(id)) grip.releasePointerCapture(id);
    }
    function update(props: Props, panes: Panes) {
        const collapsed = flag(props.collapsed);
        if (collapsed !== told) {
            el.toggleAttribute("data-collapsed",collapsed);
            told = collapsed;
        }
        const name = props.name;
        const app = props["app-id"];
        let identity = name;
        if (name && typeof app === "string" && app && props.route !== undefined) {
            if (name === "primary") identity = app;
            else if (name !== app && !name.startsWith(app+"/")) identity = app+"/"+name;
        }
        const next = name ? (root.dataset.storage || "byo.web")+".sidebar."+identity : "";
        if (key !== next) {
            cancel();
            key = next;
            saved = undefined;
            try {
                const value = key && Number(localStorage.getItem(key));
                if (value && Number.isFinite(value) && value > 0) saved = value;
            } catch { /* Session only. */ }
        }
        const positive = (key: string) => {
            const n = layoutNumber(props[key]);
            return n && n > 0 ? n : undefined;
        };
        const usual = positive("sidebar-width") ?? 240;
        const total = deck.clientWidth;
        min = positive("min-sidebar-width") ?? usual * .7;
        max = Math.max(min,Math.min(positive("max-sidebar-width") ?? usual * 1.8,Math.max(usual,total * .6)));
        const fixed = props.panes === "both" && positive("content-width");
        const split = panes.sidebar && panes.content && !el.hasAttribute("data-collapsed");
        const right = props.side === "right";
        direction = right ? -1 : 1;
        grip.hidden = !split || !!fixed || props.resizable === "false" || props.resizable === "0";
        if (grip.hidden) cancel();
        const wanted = drag?.wanted ?? saved;
        width = fixed ? Math.max(0,total-fixed-(parseFloat(getComputedStyle(deck).columnGap)||0))
            : Math.round(wanted === undefined ? usual : Math.max(min,Math.min(max,wanted)));
        deck.toggleAttribute("data-split",split);
        deck.toggleAttribute("data-right",right);
        deck.style.setProperty("--sidebar-width",width+"px");
        grip.setAttribute("aria-valuemin",String(Math.round(min)));
        grip.setAttribute("aria-valuemax",String(Math.round(max)));
        grip.setAttribute("aria-valuenow",String(width));
        grip.toggleAttribute("data-shut",!!drag && flag(props.collapsible) && drag.wanted < min*.6);
    }
    grip.onpointerdown = e => {
        if (drag || e.button !== 0 || !e.isPrimary) return;
        e.stopPropagation();
        grip.setPointerCapture(e.pointerId);
        drag = {id:e.pointerId,x:e.clientX,initial:width,wanted:width};
    };
    grip.onpointermove = e => {
        if (drag?.id !== e.pointerId) return;
        drag.wanted = drag.initial + direction*(e.clientX-drag.x);
        refresh();
    };
    grip.onpointerup = e => {
        if (drag?.id !== e.pointerId) return;
        if (grip.hasAttribute("data-shut")) {
            el.setAttribute("data-collapsed","");
            (el as HostElement).sidebarChanged?.();
        }
        else if (width !== drag.initial) remember(width);
        cancel();
        refresh();
    };
    grip.onlostpointercapture = grip.onpointercancel = () => {
        if (drag) { cancel(); refresh(); }
    };
    grip.ondblclick = () => { remember(); refresh(); };
    grip.onkeydown = e => {
        if (e.key === "Escape") cancel();
        else if (e.key === "Home") remember(min);
        else if (e.key === "End") remember(max);
        else if (e.key === "Enter") remember();
        else if (e.key === "ArrowLeft" || e.key === "ArrowRight")
            remember(Math.max(min,Math.min(max,width+direction*(e.key==="ArrowRight"?10:-10))));
        else return;
        e.preventDefault();
        e.stopPropagation();
        refresh();
    };
    return {grip,update,cancel};
}

// Keep the app's actual elements alive through transitions. The preview pane is
// inert until the app accepts Back. Resizing never starts a transition.
function navigationLayout(root: HTMLElement, compact: ReturnType<typeof compactNavigation>, el: HTMLElement, sendBack: () => void, decide: Decide) {
    const [back,deck] = hostChildren(el);
    const projection = compact.attach(el,back,deck,sendBack,()=>{ layout(); compact.headings(); });
    const sizer = sidebarSizer(root,el,deck,() => layout());
    const pages = () => hostChildren(deck).filter(child => child !== sizer.grip);
    let props: Props = {};
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    let config: PaneLayout, previous: Panes|undefined, width: number;
    interface Drag {
        id: number; controller: AbortController; claimed: boolean; offset: number;
        front: HTMLElement[]; preview: HTMLElement[];
    }
    let drag: Drag|undefined;
    let animations: Animation[] = [];

    function stop() {
        for (const animation of animations) animation.cancel();
        animations = [];
    }

    function animate(child: HTMLElement, from: number, to: number, duration: number) {
        if (!child.animate || motion.matches) return;
        const key = (x: number) => ({transform:"translate3d(" + x + "px,0,0)"});
        const animation = child.animate([key(from), key(to)], {
            duration, easing:"cubic-bezier(.22,.72,.24,1)",
        });
        animations.push(animation);
        animation.onfinish = () => { animations = animations.filter(a => a !== animation); };
    }

    function cancel(rebound = false) {
        const d = drag;
        if (!d) return;
        drag = undefined;
        d.controller.abort();
        if (deck.hasPointerCapture(d.id)) deck.releasePointerCapture(d.id);
        if (!d.claimed) return;
        for (const child of d.preview) {
            child.hidden = true;
            child.inert = false;
            delete child.dataset.preview;
        }
        for (const child of d.front) {
            child.style.removeProperty("transform");
            if (rebound && d.offset) animate(child, d.offset, 0, 150);
        }
    }

    function layout(next?: PaneLayout, updated?: Props) {
        if (updated) props = updated;
        if (next) config = next;
        const size = el.clientWidth;
        const panes = projection.project(size >= config.split ? config.wide : config.compact);
        sizer.update(props,panes);
        const changed = previous && (previous.sidebar !== panes.sidebar || previous.content !== panes.content);
        const slide = previous && changed && !panes.still && size === width && el.getClientRects().length
            && previous.sidebar !== previous.content && panes.sidebar !== panes.content;
        if (changed || width !== size || !panes.back) {
            cancel();
            stop();
        }
        const active = document.activeElement;
        const inside = el.contains(active);
        back.hidden = !panes.back;
        deck.toggleAttribute("data-can-back", panes.back);
        for (const child of pages()) {
            const side = child.dataset.id === config.sidebar;
            child.toggleAttribute("data-sidebar", side);
            if (drag?.claimed) continue;
            child.hidden = side ? !panes.sidebar || (panes.content && el.hasAttribute("data-collapsed")) : !panes.content;
            if (slide && !child.hidden) {
                const forward = panes.content !== config.reverse;
                animate(child, size * (forward ? 1 : -.28), 0, config.duration);
            }
        }
        if (inside && active?.closest("[hidden]")) {
            const target = back.hidden || !back.getClientRects().length
                ? deck.querySelector<HTMLElement>(":scope > :not([hidden]) button:enabled")
                : back;
            target?.focus({preventScroll:true});
        }
        previous = panes;
        width = size;
    }

    back.onclick = projection.goBack;
    el.onkeydown = e => {
        if (!back.hidden && ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key === "[" || e.key === "BrowserBack")) {
            e.stopPropagation();
            e.preventDefault();
            back.click();
        }
    };
    deck.onpointerdown = event => {
        if (drag) { cancel(true); return; }
        if (back.hidden || !event.isPrimary || event.button !== 0 || event.defaultPrevented) return;
        const x = event.clientX - deck.getBoundingClientRect().left;
        if (x < 0 || x > config.edge || (event.target as Element).closest("input,textarea,select,[contenteditable]")) return;
        // The innermost eligible view owns this pointer sequence.
        event.stopPropagation();
        // Prevent text selection and native drag-and-drop stealing an edge drag.
        if (event.pointerType === "mouse") event.preventDefault();
        const controller = new AbortController();
        const options = {signal:controller.signal};
        const d: Drag = {front:[], preview:[], id:event.pointerId, controller, claimed:false, offset:0};
        drag = d;
        const verdict = (e: PointerEvent) => decide(width, e.clientX - event.clientX, e.clientY - event.clientY);
        window.addEventListener("pointermove", e => {
            if (e.pointerId !== d.id) return;
            const state = verdict(e);
            if (state === 1) return cancel(true);
            if (!d.claimed) {
                if (state === 0) return;
                stop();
                d.front = pages().filter(c => !c.hidden);
                d.preview = pages().filter(c => c.hidden);
                deck.setPointerCapture(d.id);
                d.claimed = true;
                if (!motion.matches) {
                    for (const child of d.preview) {
                        child.dataset.preview = "";
                        child.inert = true;
                        child.hidden = false;
                    }
                }
            }
            if (motion.matches) return;
            d.offset = Math.min(width, Math.max(0, e.clientX - event.clientX));
            for (const child of d.front) child.style.transform = "translate3d(" + d.offset + "px,0,0)";
        }, options);
        window.addEventListener("pointerup", e => {
            if (e.pointerId !== d.id) return;
            const commit = d.claimed && verdict(e) === 3 && !back.hidden;
            cancel(!commit);
            if (commit) projection.goBack();
        }, options);
        window.addEventListener("pointercancel", e => {
            if (e.pointerId === d.id) cancel(true);
        }, options);
        deck.addEventListener("lostpointercapture", e => {
            if (e.target === deck && e.pointerId === d.id) cancel(true);
        }, options);
        window.addEventListener("blur", () => cancel(), options);
        window.addEventListener("keydown", e => {
            if (e.key === "Escape") cancel(true);
        }, options);
    };
    layout.dispose = () => { projection.dispose(); sizer.cancel(); stop(); cancel(); };
    return layout;
}
