// `native` objects: controls that are elements of the browser, see platforms/WIDGETS.md. What is on them comes from the
// daemon, which also hears what people do with them.
interface Native {
    /** What gets the focus */
    el: HTMLElement;
    update(props: Props): void;
    /** A key that nobody else has used. Returns whether the widget has. */
    key(e: KeyboardEvent): boolean;
}
interface NativeHost {
    /** Fulfilled once there is an `!ack`, or nobody has sent one for a while */
    ask(kind: string, id: string, props: Sent): Promise<unknown>;
    /** Where something is on the screen */
    place(el: Element): string;
    icon: IconService;
}

/** What the browser has. All others are drawn by the daemons. */
const nativeWidgets = ["button", "checkbox", "switch", "slider", "progress-bar", "select", "radio-group", "hyperlink"];
/** How long an answer can take after the `!ack`, before a widget shows again what its props say */
const answerTime = 1000;

/** Lines such as `value=label` */
function optionLines(value: Prop) {
    return words(value).split("\n").filter(Boolean).map((line) => {
        const at = line.indexOf("=");
        return at < 0 ? [line, line] : [line.slice(0, at), line.slice(at + 1)];
    });
}

const create = <K extends keyof HTMLElementTagNameMap>(tag: K, name = "") => {
    const el = document.createElement(tag);
    if (name) el.className = name;
    return el;
};

/** `say` sends an event. Until then, a widget can show what someone has chosen. */
type Say = (kind: string, props?: Sent) => void;
type Made = Pick<Native, "el" | "key"> & {
    show(props: Props): void;
    /** What is put into the object, if that is more than `el` */
    all?: HTMLElement;
};

/** `name` is for those that don't have their label in them. */
function describe(el: HTMLElement, props: Props, name = "") {
    const label = words(props["aria-label"]) || name;
    if (label) el.setAttribute("aria-label", label);
    else el.removeAttribute("aria-label");
    el.title = words(props.tooltip);
    if ("disabled" in el) el.disabled = flag(props.disabled);
}

function nativeButton(say: Say, icon: IconService): Made {
    const el = create("button");
    el.type = "button";
    let opensMenu = false;
    el.addEventListener("pointerdown", (e) => {
        if (opensMenu && !e.button) say("press");
    });
    el.addEventListener("click", (e) => {
        // Without a pointer, there was no `pointerdown`.
        if (!opensMenu || !e.detail) say("press");
    });
    return {
        el,
        show(props) {
            opensMenu = flag(props["opens-menu"]);
            el.dataset.variant = words(props.variant);
            el.toggleAttribute("data-default", flag(props.default));
            el.toggleAttribute("data-pressed", flag(props.pressed));
            el.toggleAttribute("data-focused", flag(props.focused));
            if (opensMenu) el.setAttribute("aria-haspopup", "menu");
            else el.removeAttribute("aria-haspopup");
            const label = words(props.label);
            if (props.icon === undefined) el.textContent = label;
            else {
                const box = create("span", "byo-native-icon");
                box.append(icon(words(props.icon)));
                el.replaceChildren(box, label && ` ${label}`);
            }
        },
        key(e) {
            if ((e.key !== "Enter" && e.key !== " ") || e.repeat) return false;
            say("press");
            return true;
        },
    };
}

function nativeCheck(say: Say, isSwitch: boolean): Made {
    const all = create("label", "byo-native-line"), el = create("input"), text = create("span");
    el.type = "checkbox";
    if (isSwitch) {
        el.setAttribute("role", "switch");
        // Only some browsers draw one. For the others, page.css does.
        if ("switch" in el) el.setAttribute("switch", "");
        else el.setAttribute("data-drawn", "");
    }
    all.append(el, text);
    el.addEventListener("change", () => say("change", { checked: String(el.checked) }));
    return {
        el, all,
        show(props) {
            el.checked = flag(props.checked);
            el.indeterminate = flag(props.mixed);
            text.textContent = words(props.label);
            all.title = words(props.tooltip);
        },
        key(e) {
            if (e.key !== " " || e.repeat) return false;
            el.click();
            return true;
        },
    };
}

function nativeRadios(say: Say, id: string): Made {
    const el = create("fieldset", "byo-native-radios");
    el.setAttribute("role", "radiogroup");
    return {
        el,
        show(props) {
            el.toggleAttribute("data-inline", flag(props.inline));
            // One can go on with the keyboard if they stay the same elements.
            const lines = optionLines(props.options);
            const old = [...el.querySelectorAll("input")];
            if (old.map((o) => o.value).join("\n") !== lines.map(([value]) => value).join("\n"))
                el.replaceChildren(...lines.map(([value]) => {
                    const line = create("label", "byo-native-line"), option = create("input");
                    option.type = "radio";
                    option.name = id;
                    option.value = value;
                    // The focus is on the whole group.
                    option.tabIndex = -1;
                    option.addEventListener("change", () => say("change", { value }));
                    line.append(option, create("span"));
                    return line;
                }));
            [...el.querySelectorAll("input")].forEach((option, i) => {
                option.checked = option.value === props.value;
                option.nextElementSibling!.textContent = lines[i][1];
            });
        },
        key: () => false,
    };
}

function nativeSelect(say: Say): Made {
    const el = create("select");
    el.addEventListener("change", () => say("change", { value: el.value }));
    return {
        el,
        show(props) {
            const options = optionLines(props.options).map(([value, label]) => {
                if (value === "-" && label === "-") return create("hr");
                const option = create("option");
                option.value = value;
                option.textContent = label;
                return option;
            });
            const hint = create("option");
            hint.textContent = words(props.placeholder);
            hint.hidden = hint.disabled = true;
            el.replaceChildren(...(props.value === undefined ? [hint] : []), ...options);
            if (props.value === undefined) el.selectedIndex = 0;
            else el.value = words(props.value);
            const width = layoutNumber(props.width);
            el.style.width = width === undefined ? "" : width + "px";
        },
        key(e) {
            if (!["Enter", " ", "ArrowDown", "ArrowUp"].includes(e.key)) return false;
            try {
                el.showPicker();
            } catch {
                // The browser only does it right after someone has done something.
                return false;
            }
            return true;
        },
    };
}

function nativeSlider(say: Say): Made {
    const all = create("div", "byo-native-stack"), head = create("div", "byo-native-head");
    const label = create("span"), text = create("span"), el = create("input"), marks = create("datalist");
    el.type = "range";
    marks.id = "byo-ticks-" + crypto.randomUUID();
    head.append(label, text);
    all.append(head, el, marks);
    let isMoving = false;
    const end = () => {
        if (isMoving) say("change", { value: String(el.valueAsNumber) });
        isMoving = false;
    };
    el.addEventListener("input", () => {
        isMoving = true;
        say("input", { value: String(el.valueAsNumber) });
    });
    el.addEventListener("change", end);
    // If it ends where it began, the browser says nothing about that.
    for (const kind of ["pointerup", "pointercancel"]) el.addEventListener(kind, () => setTimeout(end));
    return {
        el, all,
        show(props) {
            const number = (name: string) => layoutNumber(props[name]);
            const min = number("min") ?? 0, max = number("max") ?? 100, ticks = number("ticks") ?? 0;
            el.min = String(min);
            el.max = String(max);
            // The daemon rounds it.
            el.step = "any";
            el.value = String(number("value") ?? min);
            label.textContent = words(props.label);
            text.textContent = words(props.text);
            head.hidden = !label.textContent && !text.textContent;
            if (text.textContent) el.setAttribute("aria-valuetext", text.textContent);
            else el.removeAttribute("aria-valuetext");
            const places = Array.from({ length: Math.min(ticks, 100) }, (_, i) => min + ((max - min) * i) / Math.max(1, ticks - 1));
            places.push(...[number("mark")].filter((n) => n !== undefined));
            marks.replaceChildren(...places.map((place) => {
                const option = create("option");
                option.value = String(place);
                return option;
            }));
            if (places.length) el.setAttribute("list", marks.id);
            else el.removeAttribute("list");
        },
        key: () => false,
    };
}

function nativeProgress(): Made {
    const all = create("div", "byo-native-stack"), head = create("div", "byo-native-head");
    const label = create("span"), detail = create("span"), el = create("progress");
    head.append(label, detail);
    all.append(head, el);
    return {
        el, all,
        show(props) {
            const value = layoutNumber(props.value);
            if (value === undefined) el.removeAttribute("value");
            else el.value = value;
            label.textContent = words(props.label);
            detail.textContent = words(props.detail);
            head.hidden = !label.textContent && !detail.textContent;
            all.dataset.state = words(props.state);
        },
        key: () => false,
    };
}

function nativeLink(say: Say): Made {
    const el = create("a", "byo-native-link");
    let isOff = false;
    const press = () => {
        if (!isOff) say("press");
    };
    el.addEventListener("click", (e) => {
        // The app opens it, or does something else.
        e.preventDefault();
        press();
    });
    return {
        el,
        show(props) {
            const url = words(props.url);
            isOff = flag(props.disabled);
            // So the browser can show and copy it. Never one that does something by itself, such as `javascript:`.
            if (!isOff && /^(https?|mailto|tel):/i.test(url)) el.href = url;
            else el.removeAttribute("href");
            el.setAttribute("role", "link");
            if (isOff) el.setAttribute("aria-disabled", "true");
            else el.removeAttribute("aria-disabled");
            el.textContent = words(props.label) || url;
            el.toggleAttribute("data-visited", flag(props.visited));
            el.dataset.variant = words(props.variant);
        },
        key(e) {
            if (e.key !== "Enter" || e.repeat) return false;
            press();
            return true;
        },
    };
}

function nativeWidget(item: Item, host: NativeHost): Native {
    const { id } = item;
    let kind = "", made: Made | undefined;
    /** The element that was pressed with a pointer, until it is clear what that was */
    let pressed: Element | undefined;
    let isDragged = false, latest = item.props, asked = 0;
    let late: ReturnType<typeof setTimeout> | undefined;

    const say: Say = (event, props = {}) => {
        const from = pressed && host.place(pressed);
        if (event !== "input") pressed = undefined;
        isDragged = event === "input";
        clearTimeout(late);
        const own = ++asked;
        void host.ask(event, id, { ...props, seat: "seat", from }).then(() => {
            // It has changed nothing, or said no.
            if (own === asked && !isDragged) late = setTimeout(() => show(latest), answerTime);
        });
    };
    function make(widget: string) {
        if (widget === "button") return nativeButton(say, host.icon);
        if (widget === "checkbox" || widget === "switch") return nativeCheck(say, widget === "switch");
        if (widget === "radio-group") return nativeRadios(say, id);
        if (widget === "select") return nativeSelect(say);
        if (widget === "slider") return nativeSlider(say);
        if (widget === "progress-bar") return nativeProgress();
        if (widget === "hyperlink") return nativeLink(say);
        console.warn(`There is no widget ${widget}, which ${id} wants to be`);
        return undefined;
    }
    function show(props: Props) {
        if (!made) return;
        made.show(props);
        describe(made.el, props, ["slider", "progress-bar"].includes(kind) ? words(props.label) : "");
    }
    const native: Native = {
        el: item.el,
        update(props) {
            latest = props;
            const widget = words(props.widget);
            if (widget !== kind) {
                kind = widget;
                made = make(widget);
                native.el = made?.el ?? item.el;
                native.el.tabIndex = -1;
                const all = made?.all ?? made?.el;
                item.el.replaceChildren(...(all ? [all] : []));
            }
            item.el.dataset.widget = kind;
            item.el.dataset.size = words(props.size);
            // While someone drags it, only they say where it is.
            if (isDragged) return;
            clearTimeout(late);
            show(props);
        },
        key: (e) => !flag(latest.disabled) && (made?.key(e) ?? false),
    };
    item.el.addEventListener("pointerdown", (e) => {
        if (!e.button) pressed = made?.all?.localName === "div" ? made.el : (made?.all ?? made?.el);
    }, { capture: true });
    item.el.addEventListener("keydown", () => (pressed = undefined), { capture: true });
    native.update(item.props);
    return native;
}
