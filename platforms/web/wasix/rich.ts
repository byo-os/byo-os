// One flat block per BYO paragraph. List markers are presentation, never
// characters in the note or in the character offsets used by the app.
import { Schema, type Mark, type Node as DocNode } from "prosemirror-model";
import { EditorState, type Command } from "prosemirror-state";
import { EditorView } from "prosemirror-view";
import { baseKeymap, toggleMark, splitBlockKeepMarks } from "prosemirror-commands";
import { keymap } from "prosemirror-keymap";
import { history, undo, redo } from "prosemirror-history";

const blocks = new Set(["plain", "bullet", "number", "heading-1", "heading-2", "heading-3", "quote", "code"]);
const tags = { bold: "strong", italic: "em", underline: "u", strike: "s", code: "code" };
const schema = new Schema({
    nodes: {
        doc: { content: "paragraph+" },
        paragraph: {
            content: "text*",
            attrs: { kind: { default: "plain" } },
            toDOM: (node) => ["p", { "data-block": node.attrs.kind }, 0],
            parseDOM: [{ tag: "p" }],
        },
        text: { inline: true },
    },
    marks: {
        ...Object.fromEntries(
            Object.entries(tags).map(([name, tag]) => [name, { toDOM: () => [tag, 0], parseDOM: [{ tag }] }]),
        ),
        // Keep link addresses as metadata. Editing must never navigate.
        link: {
            attrs: { address: {} },
            toDOM: (mark) => ["span", { "data-link": mark.attrs.address, title: mark.attrs.address }, 0],
        },
    },
});

function cleanLink(raw: string) {
    const link = raw.trim().replaceAll(" ", "%20").replaceAll(",", "%2C");
    return /^(javascript|data|vbscript):|[\s\x00-\x1f\x7f]/i.test(link) ? "" : link;
}

function ranges(source: string, length: number, apply: (i: number, name: string) => void) {
    for (const entry of source.split(",")) {
        const match = /^(\d+)(?:-(\d+))?\s+(.+)$/.exec(entry.trim());
        if (!match) continue;
        const start = Number(match[1]),
            end = match[2] ? Number(match[2]) : start + 1;
        for (let i = start; i < Math.min(length, end); i++) apply(i, match[3]);
    }
}

function decode([value, spans, paragraphs]: RichValue) {
    const lines = value.split("\n");
    const kinds = lines.map((): string => "plain");
    ranges(paragraphs, lines.length, (i, name) => {
        if (blocks.has(name)) kinds[i] = name;
    });
    // BYO indexes Unicode scalar values. DOM positions use UTF-16 instead.
    const marks: (readonly Mark[] | undefined)[] = new Array(Array.from(value).length);
    ranges(spans, marks.length, (i, names) => {
        for (const name of names.split(/\s+/)) {
            const address = name.startsWith("link=") && cleanLink(name.slice(5));
            const mark = address
                ? schema.mark("link", { address })
                : Object.hasOwn(tags, name)
                  ? schema.mark(name)
                  : null;
            if (mark) marks[i] = mark.addToSet(marks[i] ?? []);
        }
    });
    let position = 0;
    return schema.node(
        "doc",
        null,
        lines.map((line, i) => {
            const content: DocNode[] = [];
            let run = "",
                active: readonly Mark[] = [];
            for (const c of line) {
                const next = marks[position++] ?? [];
                if (run && !sameMarks(active, next)) {
                    content.push(schema.text(run, active));
                    run = "";
                }
                active = next;
                run += c;
            }
            if (run) content.push(schema.text(run, active));
            position++;
            return schema.node("paragraph", { kind: kinds[i] }, content);
        }),
    );
}

function sameMarks(a: readonly Mark[], b: readonly Mark[]) {
    return a.length === b.length && a.every((mark, i) => mark.eq(b[i]));
}

function encode(doc: DocNode): RichValue {
    const lines: string[] = [],
        spans: string[] = [],
        paragraphs: string[] = [];
    let position = 0;
    doc.forEach((line, _, index) => {
        lines.push(line.textContent);
        if (line.attrs.kind !== "plain") paragraphs.push(index + " " + line.attrs.kind);
        line.forEach((node) => {
            const start = position;
            position += Array.from(node.textContent).length;
            const names = node.marks.map((mark) =>
                mark.type.name === "link" ? "link=" + mark.attrs.address : mark.type.name,
            );
            if (names.length) spans.push(start + "-" + position + " " + names.join(" "));
        });
        position++;
    });
    return [lines.join("\n"), spans.join(", "), paragraphs.join(", ")];
}

function paragraph(kind: string): Command {
    return (state, dispatch) => {
        if (!blocks.has(kind)) return false;
        const { from, to } = state.selection;
        const selected: number[] = [];
        state.doc.forEach((node, pos) => {
            if (pos < to && pos + node.nodeSize - 1 >= from && (from === to || pos + 1 < to))
                selected.push(pos);
        });
        const clear = selected.every((pos) => state.doc.nodeAt(pos)?.attrs.kind === kind);
        const tr = state.tr;
        for (const pos of selected) tr.setNodeMarkup(pos, undefined, { kind: clear ? "plain" : kind });
        dispatch?.(tr.scrollIntoView());
        return true;
    };
}

const enter: Command = (state, dispatch, view) => {
    const line = state.selection.$from.parent;
    const kind = line.attrs.kind;
    if (kind !== "plain" && !line.content.size) return paragraph("plain")(state, dispatch);
    return splitBlockKeepMarks(
        state,
        (tr) => {
            if (kind === "number" || kind === "bullet" || kind === "quote")
                tr.setNodeMarkup(tr.selection.$from.before(), undefined, { kind });
            dispatch?.(tr);
        },
        view,
    );
};

function createState(value: RichValue) {
    return EditorState.create({
        doc: decode(value),
        plugins: [
            history(),
            keymap({
                Enter: enter,
                "Shift-Enter": enter,
                Backspace: (state, dispatch) =>
                    state.selection.empty &&
                    !state.selection.$from.parentOffset &&
                    state.selection.$from.parent.attrs.kind !== "plain" &&
                    paragraph("plain")(state, dispatch),
                "Mod-z": undo,
                "Mod-Shift-z": redo,
                "Mod-y": redo,
                "Mod-b": toggleMark(schema.marks.bold),
                "Mod-i": toggleMark(schema.marks.italic),
                "Mod-u": toggleMark(schema.marks.underline),
                "Mod-Shift-8": paragraph("bullet"),
                "Mod-Shift-7": paragraph("number"),
            }),
            keymap(baseKeymap),
        ],
    });
}

window.byoRichField = (element, initial, input, format, entered) => {
    let tabs = false,
        submit = false;
    let previous = initial,
        disabled = false,
        lastFormat = "";
    function report(state: EditorState) {
        const { $from } = state.selection;
        const marks = state.storedMarks ?? $from.marks();
        const data: RichFormat = [
            $from.parent.attrs.kind,
            marks.map((m) => m.type.name),
            schema.marks.link.isInSet(marks)?.attrs.address ?? "",
        ];
        const key = JSON.stringify(data);
        if (key !== lastFormat) {
            lastFormat = key;
            format(data);
        }
    }
    const view: EditorView = new EditorView(element, {
        state: createState(initial),
        attributes: { role: "textbox", "aria-multiline": "true" },
        editable: () => !disabled,
        handleKeyDown(editor, event) {
            if (disabled || event.isComposing || event.shiftKey) return false;
            if (event.key === "Tab" && tabs && !event.ctrlKey && !event.altKey && !event.metaKey) {
                editor.dispatch(editor.state.tr.insertText("\t").scrollIntoView());
                return true;
            }
            if (event.key === "Enter" && submit && !event.ctrlKey && !event.metaKey && !event.altKey) {
                entered(encode(editor.state.doc)[0]);
                return true;
            }
            return false;
        },
        dispatchTransaction(tr) {
            const state = view.state.apply(tr);
            view.updateState(state);
            if (tr.docChanged) input(encode(state.doc));
            report(state);
        },
        handleDOMEvents: {
            focus: () => {
                queueMicrotask(() => {
                    if (!view.isDestroyed) report(view.state);
                });
                return false;
            },
        },
    });
    return {
        element: view.dom,
        update(value, locked, acceptsTabs, submits) {
            tabs = acceptsTabs;
            submit = submits;
            if (value.some((v, i) => v !== previous[i])) {
                previous = value;
                const current = encode(view.state.doc);
                if (value.some((v, i) => v !== current[i])) view.updateState(createState(value));
            }
            if (disabled !== locked) {
                disabled = locked;
                view.setProps({ editable: () => !disabled });
            }
        },
        format({ key, value }) {
            if (disabled) return;
            const { state, dispatch } = view;
            if (key === "paragraph") paragraph(value)(state, dispatch);
            if (key === "style" && Object.hasOwn(tags, value))
                toggleMark(schema.marks[value])(state, dispatch);
            if (key === "link") {
                const { from, to, empty } = state.selection;
                const address = cleanLink(value);
                const tr = state.tr;
                const type = schema.marks.link;
                if (empty) {
                    if (address) tr.addStoredMark(type.create({ address }));
                    else tr.removeStoredMark(type);
                } else {
                    tr.removeMark(from, to, type);
                    if (address) tr.addMark(from, to, type.create({ address }));
                }
                dispatch(tr);
            }
            view.focus();
        },
        focus: () => view.focus(),
        destroy: () => view.destroy(),
    };
};
