// Our protocol for Shiki, and one theme for all code. The colors are those of the logo, and mean the same everywhere on the
// site: green is what happens, pink is the type, and yellow is the name that someone has given it.

const name = "[a-zA-Z][a-zA-Z0-9._-]*";
const id = "[a-zA-Z_][a-zA-Z0-9_:-]*";

export const byoLanguage = {
  name: "byo",
  scopeName: "source.byo",
  patterns: [
    { match: "//.*$", name: "comment.byo" },
    { begin: "/\\*", end: "\\*/", name: "comment.byo" },
    { match: "\\\\e(_[BG]|\\\\\\\\?)|ESC|\\bST\\b", name: "constant.escape.byo" },
    {
      match: `([+@-])(${name})(?:\\s+(${id}))?(?![=\\w])`,
      captures: { 1: { name: "keyword.operator.byo" }, 2: { name: "entity.type.byo" }, 3: { name: "variable.id.byo" } },
    },
    {
      match: `([!?.])(${name})(?:\\s+([0-9]+))?(?:\\s+(${id})(?![=\\w]))?`,
      captures: {
        1: { name: "keyword.operator.byo" }, 2: { name: "entity.type.byo" },
        3: { name: "constant.numeric.byo" }, 4: { name: "variable.id.byo" },
      },
    },
    { match: `(#)(${name})`, captures: { 1: { name: "keyword.operator.byo" }, 2: { name: "entity.type.byo" } } },
    { match: `(::)(${name}|_)`, captures: { 1: { name: "keyword.operator.byo" }, 2: { name: "entity.type.byo" } } },
    { match: `(~?[a-zA-Z][a-zA-Z0-9_-]*)(=)`, captures: { 1: { name: "support.prop.byo" }, 2: { name: "punctuation.byo" } } },
    { begin: '"', end: '"', name: "string.byo", patterns: [{ match: "\\\\.", name: "constant.escape.byo" }] },
    { begin: "'", end: "'", name: "string.byo", patterns: [{ match: "\\\\.", name: "constant.escape.byo" }] },
    { match: "[{}]", name: "punctuation.byo" },
  ],
};

const color = (foreground, ...scope) => ({ scope, settings: { foreground } });

export const byoTheme = {
  name: "byo",
  type: "dark",
  colors: { "editor.background": "#000000", "editor.foreground": "#e9eaee" },
  tokenColors: [
    color("#8b919e", "comment", "punctuation.definition.comment"),
    color("#9fe89f", "string", "punctuation.definition.string"),
    color("#00ff00", "keyword", "storage", "keyword.operator.byo"),
    color("#ff6f94", "entity.type", "entity.name", "support.function", "support.class", "entity.name.function"),
    color("#ffcc00", "variable.id", "constant.numeric", "constant.language"),
    color("#b9bfcb", "support.prop", "variable", "punctuation", "meta.brace", "keyword.operator"),
    color("#7f8694", "constant.escape.byo"),
  ],
};
