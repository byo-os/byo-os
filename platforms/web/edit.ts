// The text of a field that people can edit: an element of the browser, with its caret, selection, undo, input methods and
// spelling, and what it says to screen readers. The text daemon draws all that is around it, and hears what has changed.
interface Edit {
    el: HTMLInputElement | HTMLTextAreaElement;
    update(props: Props): void;
    key(e: KeyboardEvent): void;
    message(command: Command): boolean;
}
interface EditHost {
    tell(kind: string, id: string, props: Sent): void;
    /** To what it is in, also if that is another program. Returns whether someone has used it. */
    key(e: KeyboardEvent): void;
    move(isBack: boolean): void;
}

/** Which keys there are on a phone. Other types than `text` and `password` have no selection, and change what is in them. */
const editModes: Record<string, string> = { number: "decimal", digits: "numeric", email: "email", url: "url", search: "search", phone: "tel" };

function textEdit(item: Item, host: EditHost): Edit {
    const isMultiline = flag(item.props.multiline);
    const el = document.createElement(isMultiline ? "textarea" : "input");
    el.className = "byo-edit";
    el.autocomplete = "off";
    let revision: Prop, isComposing = false, waits: Props | undefined;
    const tell = () => host.tell("input", item.id, { value: el.value, seat: "seat" });

    let atStart: string[] = [];

    function update(props: Props) {
        // It isn't changed while an input method is at work.
        if (isComposing) {
            waits = props;
            return;
        }
        if (props.revision !== revision) {
            revision = props.revision;
            const value = String(props.value ?? "");
            if (el.value !== value) el.value = value;
        }
        atStart = String(props["keys-at-start"] ?? "").split(",");
        if (flag(props.invalid)) el.setAttribute("aria-invalid", "true");
        else el.removeAttribute("aria-invalid");
        el.placeholder = String(props.placeholder ?? "");
        el.disabled = flag(props.disabled);
        el.readOnly = flag(props["read-only"]);
        el.spellcheck = props.spelling !== "none" && props.purpose !== "password";
        if (el instanceof HTMLInputElement) el.type = props.purpose === "password" ? "password" : "text";
        else el.wrap = props.wrap === "off" ? "off" : "soft";
        el.inputMode = own(editModes, words(props.purpose)) ?? "";
        el.enterKeyHint = /^(enter|done|go|next|previous|search|send)$/.test(String(props.enter)) ? String(props.enter) : "";
        for (const name of ["aria-label", "lang"]) {
            if (typeof props[name] === "string") el.setAttribute(name, props[name]);
            else el.removeAttribute(name);
        }
    }

    el.addEventListener("input", () => {
        if (!isComposing) tell();
    });
    el.addEventListener("compositionstart", () => (isComposing = true));
    el.addEventListener("compositionend", () => {
        isComposing = false;
        tell();
        if (waits) update(waits);
        waits = undefined;
    });

    function select(from: number, to: number) {
        // Programs count characters, the browser UTF-16.
        const units = (n: number) => [...el.value].slice(0, n).join("").length;
        el.setSelectionRange(units(from), units(to));
    }
    el.style.setProperty("--byo-hint", classColor("fg-faint") ?? "gray");
    item.el.append(el);
    return {
        el,
        update,
        key(e) {
            const isShortcut = e.ctrlKey || e.metaKey;
            // The app decides about these. All others are typing.
            const isAtStart = el.selectionStart === 0 && el.selectionEnd === 0 && atStart.includes(e.key);
            const isForApp = isAtStart || e.key === "Escape" || (!isMultiline && ["Enter", "ArrowUp", "ArrowDown"].includes(e.key));
            if (e.key === "Tab" && !isShortcut && !e.altKey) {
                e.preventDefault();
                host.move(e.shiftKey);
            } else if (isForApp || isShortcut) {
                if (isForApp) e.preventDefault();
                host.key(e);
            }
        },
        message({ type, props }) {
            if (type === "select-all") el.select();
            else if (type === "select") {
                const at = (name: string) => Number(props.get(name) ?? NaN);
                if (Number.isNaN(at("from"))) el.select();
                else select(at("from"), Number.isNaN(at("to")) ? at("from") : at("to"));
            } else if (type === "undo" || type === "redo" || type === "copy" || type === "cut" || type === "delete") {
                el.focus({ preventScroll: true });
                document.execCommand(type);
            } else return false;
            return true;
        },
    };
}
