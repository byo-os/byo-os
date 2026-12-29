// Keep the app's actual elements alive through transitions. The preview pane is
// inert until the app accepts Back. Resizing never starts a transition.
function navigationLayout(el, sendBack, decide) {
    const back = el.firstChild;
    const deck = el.lastChild;
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    let config, previous, width, drag;
    let animations = [];

    function stop() {
        for (const animation of animations) animation.cancel();
        animations = [];
    }

    function animate(child, from, to, duration) {
        if (!child.animate || motion.matches) return;
        const key = x => ({transform:"translate3d(" + x + "px,0,0)"});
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

    function layout(next) {
        if (next) config = next;
        const size = el.clientWidth;
        const panes = size >= config.split ? config.wide : config.compact;
        const changed = previous && (previous.sidebar !== panes.sidebar || previous.content !== panes.content);
        const slide = changed && size === width && el.getClientRects().length
            && previous.sidebar !== previous.content && panes.sidebar !== panes.content;
        if (changed || width !== size || !panes.back) {
            cancel();
            stop();
        }
        const active = document.activeElement;
        const inside = el.contains(active);
        back.hidden = !panes.back;
        deck.toggleAttribute("data-can-back", panes.back);
        for (const child of deck.children) {
            const side = child.dataset.id === config.sidebar;
            child.toggleAttribute("data-sidebar", side);
            if (drag?.claimed) continue;
            child.hidden = !(side ? panes.sidebar : panes.content);
            if (slide && !child.hidden) {
                const forward = panes.content !== config.reverse;
                animate(child, size * (forward ? 1 : -.28), 0, config.duration);
            }
        }
        if (inside && active.closest("[hidden]")) {
            const target = back.hidden
                ? deck.querySelector(":scope > :not([hidden]) button:enabled")
                : back;
            target?.focus({preventScroll:true});
        }
        previous = panes;
        width = size;
    }

    back.onclick = sendBack;
    el.onkeydown = e => {
        if (!back.hidden && e.ctrlKey && e.key === "[") {
            e.stopPropagation();
            e.preventDefault();
            back.click();
        }
    };
    deck.onpointerdown = event => {
        if (drag) { cancel(true); return; }
        if (back.hidden || !event.isPrimary || event.button !== 0 || event.defaultPrevented) return;
        const x = event.clientX - deck.getBoundingClientRect().left;
        if (x < 0 || x > config.edge || event.target.closest("input,textarea,select,[contenteditable]")) return;
        // The innermost eligible view owns this pointer sequence.
        event.stopPropagation();
        // Prevent text selection and native drag-and-drop stealing an edge drag.
        if (event.pointerType === "mouse") event.preventDefault();
        const controller = new AbortController();
        const options = {signal:controller.signal};
        const d = drag = {id:event.pointerId, controller, claimed:false, offset:0};
        const verdict = e => decide(width, e.clientX - event.clientX, e.clientY - event.clientY);
        window.addEventListener("pointermove", e => {
            if (e.pointerId !== d.id) return;
            const state = verdict(e);
            if (state === 1) return cancel(true);
            if (!d.claimed) {
                if (state === 0) return;
                stop();
                d.front = [...deck.children].filter(c => !c.hidden);
                d.preview = [...deck.children].filter(c => c.hidden);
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
            if (commit) sendBack();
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
    layout.dispose = () => { stop(); cancel(); };
    return layout;
}
