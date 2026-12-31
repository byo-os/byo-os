// What people do with the elements goes to the programs as events, like in system/compositor/src/events: through all that
// something is in, one after the other, until someone says `handled=true`. The browser does nothing by itself with a press
// or a key, except for scrolling, text fields and `native` objects.
type Answer = { handled: boolean; capture: boolean };
const eventTimeout = 500, clickTime = 500, clickDistance = 10;

function inputEvents(root: HTMLElement, tree: ReturnType<typeof objectTree>, send: (text: string) => void) {
    const numbers = new Map<string, number>();
    const waiting = new Map<string, (answer: Answer) => void>();
    // Those that let an answer time out aren't waited for until they answer again.
    const silent = new Set<string>();
    const seat = "seat";

    function tell(kind: string, id: string, props: Sent) {
        const seq = numbers.get(kind) ?? 0;
        numbers.set(kind, seq + 1);
        send(`!${kind} ${seq} ${id}${written(props)}`);
        return seq;
    }
    function ask(kind: string, id: string, props: Sent): Promise<Answer> {
        const key = `${kind} ${tell(kind, id, props)}`, client = id.split(":")[0];
        const answer = new Promise<Answer>((resolve) => {
            const late = setTimeout(() => {
                silent.add(client);
                resolve({ handled: false, capture: false });
            }, eventTimeout);
            waiting.set(key, (found) => {
                clearTimeout(late);
                waiting.delete(key);
                silent.delete(client);
                resolve(found);
            });
        });
        return silent.has(client) ? Promise.resolve({ handled: false, capture: false }) : answer;
    }

    type Step = { item: Item; how: Subscription };
    const path = (item?: Item) => {
        const all: Item[] = [];
        for (let at = item; at; at = at.parent) all.unshift(at);
        return all;
    };
    function steps(kind: string, spine: Item[]): Step[] {
        const wanted = spine.flatMap((item) => {
            const how = item.events.get(kind);
            return how ? [{ item, how }] : [];
        });
        return [...wanted.filter((s) => s.how.capture), ...wanted.filter((s) => s.how.bubble).reverse()];
    }
    /** Returns who has handled it, if anyone has. */
    async function dispatch(kind: string, spine: Item[], props: (step: Step) => Sent, captured?: (item: Item) => void) {
        const queue = steps(kind, spine);
        for (let depth = 0, step; (step = queue.shift()); ) {
            const { item, how } = step;
            if (!tree.items.has(item.id)) continue;
            if (how.passive) tell(kind, item.id, props(step));
            else {
                const answer = await ask(kind, item.id, props(step));
                if (answer.capture) captured?.(item);
                if (answer.handled) return item;
            }
            const next = how.forward && tree.items.get(how.forward.includes(":") ? how.forward : item.id.split(":")[0] + ":" + how.forward);
            if (next && depth++ < 4) queue.unshift(...steps(kind, spine.includes(next) ? spine.slice(spine.indexOf(next)) : [next]));
        }
        return undefined;
    }

    /** One after the other. While something waits, only the last of those that can be merged counts. */
    function lane() {
        const queue: { merge?: string; run(): Promise<unknown> }[] = [];
        let isBusy = false;
        return async (run: () => Promise<unknown>, merge?: string) => {
            if (merge && queue.at(-1)?.merge === merge) queue[queue.length - 1].run = run;
            else queue.push({ merge, run });
            if (isBusy) return;
            isBusy = true;
            try {
                for (let next; (next = queue.shift()); ) await next.run().catch(console.error);
            } finally {
                isBusy = false;
            }
        };
    }

    const modifiers = (e: MouseEvent | KeyboardEvent): Sent => ({
        "mod-shift": e.shiftKey, "mod-ctrl": e.ctrlKey, "mod-alt": e.altKey, "mod-meta": e.metaKey,
    });
    const extent = (el: HTMLElement) => {
        const style = getComputedStyle(el);
        return [parseFloat(style.width) || el.offsetWidth, parseFloat(style.height) || el.offsetHeight];
    };

    // Focus. `focus-over` keeps what is below it, and gives it back.
    const stack: { item: Item; scope?: Item }[] = [];
    const focused = () => stack.at(-1)?.item;
    const scopeOf = (item: Item) => path(item).reverse().find((i) => flag(i.props["focus-over"]));
    let isTouched = false;
    function unfocus(level: number) {
        while (stack.length > level) {
            const { item } = stack.pop()!;
            if (item.events.has("blur") && tree.items.has(item.id)) tell("blur", item.id, { target: item.id, seat });
        }
    }
    function showFocus() {
        const item = focused();
        const el = item?.edit?.el ?? item?.native?.el ?? item?.el;
        if (el && document.activeElement !== el) el.focus({ preventScroll: true });
    }
    function focus(item: Item) {
        const scope = scopeOf(item);
        const at = stack.findIndex((f) => f.scope === scope);
        const level = at >= 0 ? at : scope ? stack.length : 0;
        if (stack[level]?.item === item) unfocus(level + 1);
        else {
            unfocus(level);
            stack.push({ item, scope });
            const purpose = item.props["input-purpose"];
            if (item.events.has("focus"))
                tell("focus", item.id, {
                    target: item.id, seat, over: level > 0, touch: isTouched,
                    purpose: typeof purpose === "string" ? purpose : undefined,
                });
        }
        showFocus();
    }
    function blur(item: Item) {
        const level = stack.findIndex((f) => f.item === item);
        if (level < 0) return;
        unfocus(level);
        (document.activeElement as HTMLElement | null)?.blur();
        showFocus();
    }

    function reachable() {
        const now = focused();
        const scope = now && scopeOf(now);
        const found: { item: Item; group?: Item }[] = [];
        const visit = (item: Item, group?: Item) => {
            if (item !== scope && now && flag(item.props["focus-over"])) return;
            const how = item.props.focusable;
            const isGroup = flag(item.props["focus-group"]);
            const isThere = item.el.checkVisibility({ visibilityProperty: true }) && item.el.offsetWidth > 0;
            if (!isThere && item.el.childElementCount === 0) return;
            if (isThere && how === "controls") found.push({ item, group: isGroup ? undefined : group });
            else if (isThere && how !== undefined && how !== "false") found.push({ item });
            const inner = group ?? (isGroup ? item : undefined);
            for (const child of sorted(item.children)) visit(child, inner);
        };
        for (const item of scope ? [scope] : sorted([...tree.items.values()].filter((i) => !i.parent))) visit(item);
        return found;
    }
    const sorted = (all: Item[]) => {
        const order = (i: Item) => layoutNumber(i.props.order) ?? 0;
        return [...all].sort((a, b) => order(a) - order(b));
    };
    function go(item: Item) {
        focus(item);
        item.el.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
    function moveFocus(isBack: boolean) {
        const now = focused();
        const stops: { item: Item; group?: Item }[] = [];
        for (const next of reachable()) {
            const stop = next.group && stops.find((s) => s.group === next.group);
            if (!stop) stops.push({ ...next });
            else if (next.item === now) stop.item = now;
        }
        if (!stops.length) return;
        const at = stops.findIndex((s) => s.item === now);
        const next = at < 0 ? (isBack ? stops.length - 1 : 0) : at + (isBack ? -1 : 1);
        go(stops[(next + stops.length) % stops.length].item);
    }
    function moveInGroup(e: KeyboardEvent) {
        const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
        const now = focused();
        if (!by || e.shiftKey || e.ctrlKey || e.altKey || e.metaKey || now?.props.focusable !== "controls") return false;
        const all = reachable();
        const group = all.find((f) => f.item === now)?.group;
        const members = group ? all.filter((f) => f.group === group) : [];
        if (members.length < 2) return false;
        const next = members[members.findIndex((f) => f.item === now) + by];
        if (next) go(next.item);
        return true;
    }
    const press = (item: Item) => dispatch("click", path(item), () => ({ target: item.id, seat }));

    // Keys
    const keys = lane();
    const taken = new Set<string>();
    root.ownerDocument.addEventListener("keydown", (e) => {
        if (e.isComposing) return;
        const item = focused();
        // In a native field, typing is up to the browser. Programs still hear of what isn't text.
        if (item?.edit) {
            item.edit.key(e);
            return;
        }
        // The browser keeps its own shortcuts, and its keys.
        if (!e.ctrlKey && !e.metaKey && !/^F\d+$/.test(e.key)) e.preventDefault();
        if (moveInGroup(e)) {
            taken.add(e.code);
            return;
        }
        void keys(() => key("keydown", e));
    });
    root.ownerDocument.addEventListener("keyup", (e) => {
        if (focused()?.edit || taken.delete(e.code)) return;
        if (e.key === " ") e.preventDefault();
        void keys(() => key("keyup", e));
    });
    const keyProps = (e: KeyboardEvent, target: Item): Sent => {
        const isText = e.type === "keydown" && [...e.key].length === 1 && !e.ctrlKey && !e.metaKey;
        return {
            key: e.key, code: e.code, text: isText ? e.key : undefined, repeat: e.repeat, ...modifiers(e),
            target: target.id, keyboard: "keyboard", seat,
        };
    };
    async function key(kind: string, e: KeyboardEvent, isText = false) {
        const target = focused();
        if (!target) {
            if (kind === "keydown" && e.key === "Tab") moveFocus(e.shiftKey);
            return false;
        }
        const props = keyProps(e, target);
        if (await dispatch(kind, path(target), () => props)) return true;
        if (kind !== "keydown" || isText) return false;
        // A key never does something in both.
        if (target.native && !e.ctrlKey && !e.metaKey && !e.altKey && target.native.key(e)) return true;
        if (props.text)
            await dispatch("textinput", path(target), () => ({ text: props.text, seat, target: target.id }));
        if (e.ctrlKey || e.altKey || e.metaKey) return false;
        if (e.key === "Tab") moveFocus(e.shiftKey);
        else if (!target.native && (e.key === "Enter" || e.key === " ") && !e.repeat && !e.shiftKey && focused()?.props.focusable === "controls")
            await press(focused()!);
        return false;
    }

    // Pointers
    type Press = { path: Item[]; x: number; y: number; at: number };
    interface Pointer {
        lane: ReturnType<typeof lane>;
        over: Item[];
        presses: Map<number, Press>;
        /** Before `presses` has it, as events wait for each other */
        isPressed?: boolean;
        captured?: Item;
        last?: { id: string; x: number; y: number; at: number };
    }
    const pointers = new Map<number, Pointer>();
    const pointer = (e: PointerEvent) => {
        // Each finger is a new one.
        let found = pointers.get(e.pointerId);
        if (!found) pointers.set(e.pointerId, (found = { lane: lane(), over: [], presses: new Map() }));
        return found;
    };
    const below = (e: MouseEvent) => tree.of(document.elementFromPoint(e.clientX, e.clientY));

    function place(e: MouseEvent, item: Item): Sent {
        const rect = item.el.getBoundingClientRect();
        const [width, height] = extent(item.el);
        return {
            x: (e.clientX - rect.left) * (rect.width ? width / rect.width : 1),
            y: (e.clientY - rect.top) * (rect.height ? height / rect.height : 1),
            width, height,
        };
    }
    function pointerProps(e: PointerEvent | WheelEvent, item: Item, target?: Item, verbose = false): Sent {
        const outer = root.getBoundingClientRect();
        const [width, height] = target ? extent(target.el) : [];
        const isPointer = e instanceof PointerEvent, type = isPointer ? e.pointerType : "mouse";
        const isPress = ["pointerdown", "pointerup"].includes(e.type);
        return {
            ...place(e, item),
            target: target?.id, "target-width": width, "target-height": height,
            "client-x": e.clientX - outer.left, "client-y": e.clientY - outer.top,
            // The browser swaps the middle and right button in `buttons`, as the W3C does.
            button: isPress ? String(e.button) : undefined, buttons: e.buttons ? String(e.buttons) : undefined,
            "pointer-type": verbose || type !== "mouse" ? type || "mouse" : undefined,
            ...modifiers(e),
            "on-draggable": isPress && path(target).some((i) => flag(i.props.draggable)),
            "pointer-id": verbose && isPointer ? String(e.pointerId) : undefined,
            primary: verbose && isPointer && e.isPrimary,
            pressure: isPointer && (verbose || e.pressure) ? e.pressure.toFixed(2) : undefined,
            seat,
        };
    }

    function hover(p: Pointer, e: PointerEvent, over: Item[]) {
        const target = over.at(-1);
        const tellAll = (kind: string, all: Item[]) => {
            for (const item of all)
                if (item.events.has(kind) && tree.items.has(item.id)) tell(kind, item.id, pointerProps(e, item, target));
        };
        tellAll("pointerleave", p.over.filter((i) => !over.includes(i)).reverse());
        tellAll("pointerenter", over.filter((i) => !p.over.includes(i)));
        p.over = over;
    }
    function release(p: Pointer, e: PointerEvent) {
        if (p.captured && tree.items.has(p.captured.id))
            tell("lostpointercapture", p.captured.id, { "pointer-id": String(e.pointerId) });
        p.captured = undefined;
    }
    const near = (e: MouseEvent, at: { x: number; y: number }) => Math.hypot(e.clientX - at.x, e.clientY - at.y) <= clickDistance;

    async function point(kind: string, p: Pointer, e: PointerEvent, over: Item[]) {
        const target = over.at(-1);
        const step = ({ item, how }: Step) => pointerProps(e, item, target, how.verbose);
        if (kind === "pointerdown") p.presses.set(e.button, { path: over, x: e.clientX, y: e.clientY, at: e.timeStamp });
        const spine = p.captured ? [p.captured] : over;
        await dispatch(kind, spine, step, (item) => {
            if (p.captured === item || !p.presses.size) return;
            release(p, e);
            p.captured = item;
            tell("gotpointercapture", item.id, { "pointer-id": String(e.pointerId) });
        });
        if (kind === "pointercancel") {
            p.presses.clear();
            release(p, e);
        }
        if (kind !== "pointerup") return;
        const pressed = p.presses.get(e.button);
        p.presses.delete(e.button);
        if (!e.buttons) {
            p.presses.clear();
            release(p, e);
        }
        if (!pressed || !near(e, pressed) || e.timeStamp - pressed.at > clickTime) return;
        const common = over.filter((item, i) => pressed.path[i] === item && tree.items.has(item.id));
        const on = common.at(-1);
        if (!on) return;
        const click = ({ item, how }: Step) => pointerProps(e, item, on, how.verbose);
        if (e.button) {
            await dispatch("auxclick", common, click);
            return;
        }
        await dispatch("click", common, click);
        const last = p.last;
        p.last = { id: on.id, x: e.clientX, y: e.clientY, at: e.timeStamp };
        if (last?.id === on.id && near(e, last) && e.timeStamp - last.at <= clickTime) {
            p.last = undefined;
            await dispatch("dblclick", common, click);
        }
    }

    root.addEventListener("pointerdown", (e) => {
        // The bar of a window, for example
        if (!below(e) && e.target !== root) return;
        const p = pointer(e), item = below(e), over = path(item);
        isTouched = e.pointerType === "touch";
        const takes = [...over].reverse().find((i) => i.props.focusable === "tab" || (flag(i.props.focusable) && i.props.focusable !== "controls"));
        if (item?.native) {
            hover(p, e, over);
            return;
        }
        if (!item?.edit) {
            // Also outside of the page, while it is pressed
            if (e.pointerType !== "touch") root.setPointerCapture(e.pointerId);
            hover(p, e, over);
        }
        p.isPressed = true;
        void p.lane(() => point("pointerdown", p, e, over));
        if (takes && takes.props.focusable !== "tab") void keys(async () => {
            if (tree.items.has(takes.id)) focus(takes);
        });
    });
    // Otherwise, the browser would move the focus, or select text. These two wouldn't work without that.
    const dragged = new Set(["slider", "select"]);
    root.addEventListener("mousedown", (e) => {
        const item = below(e);
        if (!item?.edit && !dragged.has(words(item?.native && item.props.widget))) e.preventDefault();
    });
    root.addEventListener("pointermove", (e) => {
        const p = pointer(e), over = path(below(e));
        hover(p, e, over);
        void p.lane(() => point("pointermove", p, e, over), "move");
    });
    for (const kind of ["pointerup", "pointercancel"] as const)
        root.addEventListener(kind, (e) => {
            const p = pointer(e), over = path(below(e));
            // What a widget is pressed for, it says itself. Whatever it is in would take it for a press of its own.
            if (p.presses.size || p.isPressed || !over.at(-1)?.native) void p.lane(() => point(kind, p, e, over));
            p.isPressed = false;
            if (e.pointerType === "touch") {
                hover(p, e, []);
                pointers.delete(e.pointerId);
            }
        });
    root.addEventListener("pointerleave", (e) => hover(pointer(e), e, []));
    root.addEventListener("contextmenu", (e) => {
        if (!below(e)?.edit) e.preventDefault();
    });
    // Screen readers press without a pointer. The browser does it, too, for a button that has the focus, but keys are
    // sent above, so this isn't one of those.
    root.addEventListener("click", (e) => {
        const item = tree.of(e.target as Element);
        if (e.detail || !item || item.edit || item.native) return;
        // Not all controls wait for a click. They get what a pointer in their middle would do.
        const rect = item.el.getBoundingClientRect(), over = path(item);
        const at = { clientX: rect.left + rect.width / 2, clientY: rect.top + rect.height / 2, pointerId: -1, pointerType: "mouse" };
        const p: Pointer = { lane: lane(), over: [], presses: new Map() };
        for (const [kind, buttons] of [["pointerdown", 1], ["pointerup", 0]] as const) {
            const made = new PointerEvent(kind, { ...at, buttons });
            void p.lane(() => point(kind, p, made, over));
        }
    });
    root.addEventListener("focusin", (e) => {
        const item = tree.of(e.target as Element);
        if (item && item !== focused() && item.props.focusable !== undefined) focus(item);
    });

    // Scrolling is up to the browser. Who wants to know hears where it is.
    const scrolling = lane();
    const places = new WeakMap<Item, [number, number]>();
    root.addEventListener("scroll", (e) => {
        const item = tree.of(e.target as Element);
        if (!item || item.el !== e.target) return;
        void scrolling(async () => {
            const { el } = item;
            const [x, y] = places.get(item) ?? [0, 0];
            places.set(item, [el.scrollLeft, el.scrollTop]);
            await dispatch("scroll", path(item), (step) => {
                const [width, height] = extent(step.item.el);
                return {
                    x: 0, y: 0, width, height, target: item.id, "delta-x": x - el.scrollLeft, "delta-y": y - el.scrollTop,
                    "content-width": el.scrollWidth, "content-height": el.scrollHeight,
                    "viewport-width": el.clientWidth, "viewport-height": el.clientHeight,
                    "scroll-x": el.scrollLeft, "scroll-y": el.scrollTop, "scroll-overflow-x": 0, "scroll-overflow-y": 0, seat,
                };
            });
        }, "scroll " + item.id);
    }, { capture: true, passive: true });
    root.addEventListener("wheel", (e) => {
        const over = path(below(e));
        const scrolls = over.some(({ el }) => {
            const style = getComputedStyle(el);
            const y = el.scrollHeight > el.clientHeight && /auto|scroll/.test(style.overflowY) && e.deltaY;
            return y || (el.scrollWidth > el.clientWidth && /auto|scroll/.test(style.overflowX) && e.deltaX);
        });
        if (scrolls || !over.some((i) => i.events.has("scroll"))) return;
        e.preventDefault();
        const step = e.deltaMode ? 20 : 1;
        void scrolling(async () => {
            const more = ({ item }: Step) => ({
                ...pointerProps(e, item, over.at(-1)), "delta-x": -e.deltaX * step, "delta-y": -e.deltaY * step,
            });
            await dispatch("scroll", over, more);
        });
    }, { passive: false });

    return {
        tell, ask, focus, blur, focused, dispatch, path, key, keys, moveFocus,
        acknowledge(command: Command) {
            const is = (name: string) => command.props.get(name) === "true" || command.props.get(name) === true;
            waiting.get(`${command.id} ${command.seq}`)?.({ handled: is("handled"), capture: is("capture") });
        },
        made(item: Item) {
            const wish = item.props.autofocus;
            if (wish !== undefined && !stack.some((f) => f.scope === scopeOf(item))) focus(item);
        },
        gone(item: Item) {
            for (let level = stack.length - 1; level >= 0; level--)
                if (stack[level].item === item) stack.splice(level, 1);
            for (const p of pointers.values()) if (p.captured === item) p.captured = undefined;
        },
        showFocus,
    };
}
