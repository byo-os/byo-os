# Glossaries

One file for each language, so that the same thing is called the same everywhere, and as people know it from the systems that they have used. Whoever
translates reads the file of the language first. `terms.txt` has all terms in English, one in each line, with what is meant after `#` if it could be
something else. Each file has all of them, in the same order.

```toml
language = "pt-BR"
name = "Português (Brasil)"

# What translators have to know, in a few lines each
[style]
address = "“você”, and buttons in the infinitive: “Salvar”, “Cancelar”"
capitals = "Title Case for menus and buttons, as on macOS; sentence case elsewhere"
quotes = "“ ”, with ‘ ’ inside"
punctuation = "…"
numbers = "1.234,5; 50%; 12 MB"
other = "…"

[[term]]
en = "Folder"
to = "Pasta"
avoid = ["Diretório"]           # only if people would often choose that
note = "feminine"               # gender, plural, or when it is something else. Only if it helps
```

Terms follow what macOS, Windows, GNOME and KDE call them in that language. If these differ, it is the one on macOS, unless it is unusual for everyone else. Names of our own
apps are ordinary words (“Notes”, “Files”), and are translated.
