// What GRAMMAR.md says, for whoever is at the other end of the pipe of an orchestrator.
type Given = Map<string, string | true | null>;
interface Command {
    /** One of + - @ ! ? . # */
    op: string;
    type: string;
    id: string;
    seq: number;
    props: Given;
    children?: Command[];
}

const wordEnd = /[\s{}="'~\\,!?]/;
const escapes: Record<string, string> = { n: "\n", r: "\r", t: "\t", 0: "\0", e: "\x1b" };

function parseCommands(text: string): Command[] {
    let at = 0;
    const space = () => {
        while (at < text.length && /\s/.test(text[at])) at++;
    };
    const fail = (what: string): never => {
        throw new SyntaxError(`${what} at ${at}: ${text.slice(at, at + 40)}`);
    };
    function word() {
        const from = at;
        while (at < text.length && !wordEnd.test(text[at])) at++;
        return at > from ? text.slice(from, at) : fail("Missing word");
    }
    function value() {
        const quote = text[at];
        if (quote !== '"' && quote !== "'") return word();
        at++;
        let result = "";
        for (;;) {
            const c = text[at++];
            if (c === undefined) return fail("Open quote");
            if (c === quote) return result;
            if (c !== "\\") result += c;
            else {
                const next = text[at++];
                result += escapes[next] ?? next;
            }
        }
    }
    function props(): Given {
        const all: Given = new Map();
        for (;;) {
            space();
            const c = text[at];
            if (c === "~") {
                at++;
                all.set(word(), null);
            } else if (c && /[a-zA-Z]/.test(c)) {
                const name = word();
                if (text[at] === "=") {
                    at++;
                    all.set(name, value());
                } else all.set(name, true);
            } else return all;
        }
    }
    function block(depth: number): Command[] {
        if (depth > 256) fail("Too deep");
        const all: Command[] = [];
        for (;;) {
            space();
            if (at >= text.length) return depth ? fail("Open block") : all;
            const op = text[at++];
            if (op === "}") return depth ? all : fail("Unexpected }");
            if (!"+-@!?.#".includes(op)) {
                at--;
                fail("Unexpected character");
            }
            let type = word();
            const command: Command = { op, type, id: "", seq: 0, props: new Map() };
            if (op === "#") {
                // Nobody sends these to a compositor. They have no props.
                while (at < text.length && !/[+\-@!?.#}]/.test(text[at])) at++;
                continue;
            }
            space();
            if (op === "!" && type === "ack") {
                command.type = "ack";
                command.id = type = word();
                space();
                command.seq = Number(word());
            } else {
                const first = word();
                if (op === "!" || op === "?" || (op === "." && /^\d/.test(first))) {
                    command.seq = Number(first);
                    if (op !== ".") {
                        space();
                        command.id = word();
                    }
                } else command.id = first;
            }
            if (op !== "-") command.props = props();
            space();
            if (text[at] === "{") {
                at++;
                command.children = block(depth + 1);
            }
            all.push(command);
        }
    }
    return block(0);
}

type Sent = Record<string, string | number | boolean | undefined>;

/** The props that are neither undefined nor false. Numbers have one digit after the point, as those of the compositor. */
function written(props: Sent) {
    let text = "";
    for (const [key, value] of Object.entries(props)) {
        if (value === undefined || value === false) continue;
        text += " " + key;
        if (value === true) continue;
        const word = typeof value === "number" ? String(Math.round(value * 10) / 10) : value;
        // The same words as `is_bare` of the emitter in libs/byo
        text += /^(?:-?[a-zA-Z0-9_:%])[a-zA-Z0-9:._%/-]*$/.test(word)
            ? "=" + word
            : '="' + word.replace(/["\\]/g, "\\$&").replaceAll("\n", "\\n").replaceAll("\r", "\\r")
                  .replaceAll("\t", "\\t").replaceAll("\0", "\\0").replaceAll("\x1b", "\\e") + '"';
    }
    return text;
}

/** Finds the escape sequences in what comes out of a pipe, however it is cut. */
function apcReader(found: (kind: string, payload: string) => void) {
    const decoder = new TextDecoder();
    let rest = "";
    return (chunk: Uint8Array) => {
        rest += decoder.decode(chunk, { stream: true });
        for (;;) {
            const start = rest.indexOf("\x1b_");
            if (start < 0) {
                // The first half of one, maybe
                rest = rest.endsWith("\x1b") ? "\x1b" : "";
                return;
            }
            const end = rest.indexOf("\x1b\\", start + 2);
            if (end < 0) {
                rest = rest.slice(start);
                return;
            }
            const payload = rest.slice(start + 2, end);
            rest = rest.slice(end + 2);
            found(payload[0] ?? "", payload.slice(1));
        }
    };
}
