#!/usr/bin/env python3
"""Writes down how the processes of Ladybird talk to each other, for `src/wire.rs`.

    schema.py <checkout of Ladybird> <version> > <version>.schema

The messages come from the `.ipc` files. What is in them is either defined there as well, or in C++, where most types
have a `decode()` that reads one field after the other. That is what this reads. Those that do something else are in
`BY_HAND`. A type that can't be read is left out, with a remark on stderr: messages that have it are skipped.
"""

import re
import sys
from pathlib import Path

ENDPOINTS = ["Services/Hub/HubClient.ipc", "Services/Hub/HubServer.ipc"]
PLACES = ["AK", "Libraries", "Services/Hub", "Services/RequestServer"]

PRIMITIVES = {
    "bool", "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f32", "f64", "String", "Utf16String", "Bytes",
    "File", "Empty",
}
SAME = {
    "float": "f32", "double": "f64", "size_t": "u64", "int": "i32", "ByteString": "Bytes", "StringView": "String",
    "Utf16FlyString": "Utf16String", "FlyString": "String", "ByteBuffer": "Bytes", "JsonValue": "String",
    "UnixDateTime": "i64", "MonotonicTime": "i64", "Color": "u32", "Gfx::Color": "u32", "IPC::File": "File",
    "char16_t": "u16", "AK::UnixDateTime": "i64", "AK::Empty": "Empty", "IPv4Address": "u32",
    "SelectItemSeparator": "Empty", "Web::Gamepad::GamepadHandle": "u32",
    "Web::HTML::VisibilityState": "Web::Bindings::DocumentVisibilityState",
}

# What does more than to read its fields.
BY_HAND = """
struct AK::Duration { i64 seconds; u32 nanoseconds; }
struct Core::AnonymousBuffer { Optional<Core::AnonymousBufferData> data; }
struct Core::AnonymousBufferData { u64 size; File file; }
struct URL::URL { String url; Optional<URL::BlobURLEntry> blob; }
struct URL::BlobURLEntry { Optional<u64> token; URL::Origin origin; }
using URL::Origin = Variant<URL::Origin::Tuple, URL::Origin::OpaqueData>;
struct URL::Origin::Tuple { Optional<String> scheme; URL::Host host; Optional<u16> port; Optional<URL::Host> domain; }
struct URL::Origin::OpaqueData { Vector<u8> nonce; u8 type; Optional<URL::Origin::Tuple> precursor; }
using URL::Host = Variant<u32, Vector<u8>, String, String>;
struct Gfx::ShareableBitmap { Optional<Gfx::BitmapData> data; }
struct Gfx::BitmapData { File file; Gfx::IntSize size; u32 format; u32 alpha_type; }
using Gfx::SharedImage = Variant<Gfx::ShareableBitmap, Gfx::LinuxDmaBufHandle>;
struct Gfx::LinuxDmaBufHandle { Gfx::IntSize size; u32 drm_format; u64 modifier; Vector64<Gfx::LinuxDmaBufPlane> planes; Vector64<File> objects; }
struct Gfx::LinuxDmaBufPlane { u32 object_index; u32 offset; u32 pitch; }
struct Web::UpgradeInsecureRequests::UpgradeInsecureNavigationsSet { Vector<Web::UpgradeInsecureRequests::Tuple> tuples; }
struct Web::UpgradeInsecureRequests::Tuple { URL::Host host; Optional<u16> port; }
struct Web::MediaSession::MediaSessionState { u64 activation_counter; String title; String artist; String album; Web::Bindings::MediaSessionPlaybackState playback_state; Optional<Web::MediaSession::MediaSessionPositionState> position; Vector<Web::Bindings::MediaSessionAction> supported_actions; Optional<Gfx::ShareableBitmap> artwork; }
struct Gfx::IntPoint { i32 x; i32 y; }
struct Gfx::FloatPoint { f32 x; f32 y; }
struct Gfx::IntSize { i32 width; i32 height; }
struct Gfx::IntRect { i32 x; i32 y; i32 width; i32 height; }
struct Web::DevicePixelPoint { i32 x; i32 y; }
struct Web::DevicePixelSize { i32 width; i32 height; }
struct Web::DevicePixelRect { i32 x; i32 y; i32 width; i32 height; }
"""


def without_comments(text):
    return re.sub(r"//[^\n]*|/\*.*?\*/", "", text, flags=re.S)


class Source:
    def __init__(self, root):
        self.enums, self.usings, self.distinct, self.structs, self.decoders = {}, {}, {}, {}, {}
        for place in PLACES:
            for path in sorted((root / place).rglob("*")):
                if "/Rust/" in str(path) or path.suffix not in (".h", ".cpp", ".ipc"):
                    continue
                text = without_comments(path.read_text(errors="replace"))
                if path.suffix == ".ipc":
                    self.read_ipc(text)
                else:
                    self.read_cpp(text)

        for path in sorted((root / "Libraries/LibWeb").rglob("*.idl")):
            for name, body in re.findall(r"\benum (\w+) \{(.*?)\}", without_comments(path.read_text()), re.S):
                values = [(value or "empty", number) for number, value in enumerate(re.findall(r'"([\w-]*)"', body))]
                self.enums["Web::Bindings::" + name] = ("u8", values)

    def read_ipc(self, text):
        for name, body in re.findall(r"\bstruct ([\w:]+) \{(.*?)\n\}", text, re.S):
            self.structs[name] = [field(line) for line in body.split(";") if line.strip()]
        for name, underlying, body in re.findall(r"\benum ([\w:]+) : (\w+) \{(.*?)\n\}", text, re.S):
            self.enums[name] = (underlying, members(body))

    def read_cpp(self, text):
        for match in re.finditer(r"ErrorOr<(?:::)?([^;{}()]+)> (?:IPC::)?decode\(Decoder&(?: decoder)?\)\s*\{", text):
            self.decoders[match[1]] = block(text, match.end())
        for name in re.finditer(r"AK_TYPEDEF_DISTINCT_\w+\((\w+), (\w+)", text):
            self.distinct[name[2]] = name[1]
        # Which namespace or type each place is in.
        scopes = []
        token = re.compile(
            r"namespace ([\w:]+) \{|\b(?:struct|class)\s+(?:\w+_API\s+)?([\w:]+)(?:\s+final)?(?:\s*:[^;{(]*)?\s*\{"
            r"|\benum(?: class| struct)?\s+(\w+)(?:\s*:\s*(\w+))?\s*\{|\busing (\w+) = (Variant<[^;]*>);|([{}])"
        )
        position = 0
        while match := token.search(text, position):
            position = match.end()
            name = "::".join(scope for scope in scopes if scope)
            prefix = name + "::" if name else ""
            if match[1] or match[2]:
                scopes.append(match[1] or match[2])
            elif match[3]:
                body = block(text, position)
                self.enums.setdefault(prefix + match[3], (match[4] or "i32", members(body)))
                position += len(body) + 1
            elif match[5]:
                self.usings.setdefault(prefix + match[5], re.sub(r"\s+", " ", match[6]))
            elif match[7] == "{":
                scopes.append("")
            elif scopes:
                scopes.pop()


def block(text, start):
    """What is between the braces, of which the first is right before `start`."""
    depth, end = 1, start
    while depth:
        depth += {"{": 1, "}": -1}.get(text[end], 0)
        end += 1
    return text[start : end - 1]


def field(line):
    line = re.sub(r"\[[\w, =+]*\]", "", line).strip()
    kind, name = line.rsplit(None, 1)
    return re.sub(r"\s+", " ", kind), name


def members(body):
    result, value = [], 0
    if "#" in body:
        return None
    for member in filter(None, (part.strip() for part in body.split(","))):
        name, _, given = member.partition("=")
        if given:
            if not re.fullmatch(r"[\w\s<|()~&+-]+", given):
                return None
            try:
                value = eval(given, {"__builtins__": {}}, dict(result))
            except Exception:
                return None
        result.append((name.strip(), value))
        value += 1
    return result


def fields_of_decoder(body):
    """The fields, if the function only reads them one after the other."""
    if re.search(r"\b(for|while|switch|if)\b", re.sub(r"if \([^{}]*?\)\s*return Error::[^;]*;", "", body)):
        return None
    fields = []
    for match in re.finditer(r"decoder\.decode<", body):
        depth, end = 1, match.end()
        while depth:
            depth += {"<": 1, ">": -1}.get(body[end], 0)
            end += 1
        name = re.search(r"(\w+) = [^;=]*$", body[: match.start()])
        fields.append((re.sub(r"\s+", " ", body[match.end() : end - 1]), name[1] if name else f"field{len(fields)}"))
    return fields or None


def find(table, name, scope):
    """Looks a name up from the innermost scope outwards, as C++ does."""
    name = name.removeprefix("::")
    parts = scope.split("::") if scope else []
    while True:
        full = "::".join(parts + [name])
        if full in table:
            return full
        if not parts:
            break
        parts.pop()
    ends = [known for known in table if known.endswith("::" + name)]
    if len(ends) > 1:
        ends = [end for end in ends if end.split("::")[0] == scope.split("::")[0]]
    return ends[0] if len(ends) == 1 else None


def split(arguments):
    parts, depth, part = [], 0, ""
    for char in arguments:
        depth += {"<": 1, ">": -1}.get(char, 0)
        if char == "," and not depth:
            parts.append(part.strip())
            part = ""
        else:
            part += char
    return parts + [part.strip()]


class Writer:
    def __init__(self, source):
        self.source, self.done, self.lines, self.missing = source, {}, [], set()
        for name, body in re.findall(r"struct ([\w:]+) \{(.*?)\}", BY_HAND):
            source.structs[name] = [field(line) for line in body.split(";") if line.strip()]
            source.decoders.pop(name, None)
        for name, what in re.findall(r"using ([\w:]+) = (.*);", BY_HAND):
            source.usings[name] = what

    def type(self, name, scope):
        name = SAME.get(name, name)
        if name in PRIMITIVES:
            return name
        if match := re.fullmatch(r"([\w:]+)<(.*)>", name):
            outer = {"ReadonlySpan": "Vector", "Array": "Vector"}.get(match[1].split("::")[-1], match[1])
            inner = split(match[2])
            if outer == "Vector":
                inner = inner[:1]
            if outer in ("Vector", "Vector64", "Optional", "Variant"):
                return f"{outer}<{', '.join(self.type(part, scope) for part in inner)}>"
            self.missing.add(name)
            return "Unknown"
        if name.split("::")[-1] in self.source.distinct:
            return self.type(self.source.distinct[name.split("::")[-1]], scope)
        source = self.source
        if full := find(source.structs, name, scope):
            return self.define(full, lambda: self.struct(full, source.structs[full]))
        if full := find(source.usings, name, scope):
            inner = full.rsplit("::", 1)[0]
            return self.define(full, lambda: f"using {full} = {self.type(source.usings[full], inner)};")
        if full := find(source.enums, name, scope):
            return self.define(full, lambda: self.enum(full))
        if full := find(source.decoders, name, scope):
            if fields := fields_of_decoder(source.decoders[full]):
                named = full if "::" in full else name
                return self.define(named, lambda: self.struct(named, fields))
        self.missing.add(name)
        return "Unknown"

    def define(self, name, what):
        if name not in self.done:
            self.done[name] = True
            self.lines.append(what())
        return name

    def struct(self, name, fields):
        scope = name.rsplit("::", 1)[0] if "::" in name else ""
        inside = "".join(f" {self.type(kind, scope)} {field};" for kind, field in fields)
        return f"struct {name} {{{inside} }}"

    def enum(self, name):
        underlying, values = self.source.enums[name]
        inside = ", ".join(f"{value} = {number}" for value, number in values or [])
        return f"enum {name} : {SAME.get(underlying, underlying)} {{ {inside} }}"

    def endpoint(self, text):
        text = without_comments(text)
        name, body = re.search(r"endpoint (\w+)\s*\{(.*)\n\}", text, re.S).groups()
        lines = []
        for line in filter(None, (line.strip() for line in body.split("\n"))):
            message, inputs, arrow, outputs = re.fullmatch(r"(\w+)\((.*?)\) (=\||=>)(?: \((.*)\))?", line).groups()
            sides = [
                ", ".join(f"{self.type(kind, '')} {field}" for kind, field in map(field, filter(None, split(side))))
                for side in (inputs, outputs or "")
            ]
            lines.append(f"    {message}({sides[0]})" + (f" => ({sides[1]})" if arrow == "=>" else ""))
        return f"endpoint {name} {{\n" + "\n".join(lines) + "\n}"


def main():
    root, version = Path(sys.argv[1]), sys.argv[2]
    writer = Writer(Source(root))
    endpoints = [writer.endpoint((root / path).read_text()) for path in ENDPOINTS]
    # Sent when the program is started, not in a message.
    writer.type("Hub::UIInfo", "")
    print(f"# How the processes of Ladybird {version} talk to each other, written by schema.py from its source code,")
    print("# which is Copyright (c) 2018-present, the Ladybird developers, under the BSD-2-Clause license.")
    print("\n".join(sorted(writer.lines)))
    print("\n".join(endpoints))
    for name in sorted(writer.missing):
        print("left out:", name, file=sys.stderr)


main()
