<!-- org.byo.Translations | org.byo.Translations | translation, translate, localization, gettext, po, pot, poedit, plural, glossary, language, strings -->
# Translations

Translate the texts of an app into another language. Translations opens PO files, which most apps and websites can use, and templates (POT files).

## Start a new translation

1. Choose *File › New from Template…*, or press ⌘N, and choose the POT file of the app.
2. Choose the language. The plural forms are filled in for you.
3. Press ⌘S to save the translation.

To continue with a translation, press ⌘O, or drag the file to the window.

## Translate

1. Choose a text in the list.
2. Type the translation below the original.
3. Press ⌘↩ to approve it and continue with the next text that isn’t finished.

Parts such as `{name}` are replaced by the app, so they have to be in the translation, too. Click one below the original to insert it. To see what the text will look like, enter your own values under *Preview*.

If a text has plurals, there’s a field for each form that your language has, with the numbers it’s used for.

## Find what’s left to do

Choose *Untranslated*, *Needs Work* or *With Problems* above the list. A text stays in the list while you work on it. The bar below the list shows how much is translated.

A text needs work if it’s only similar to one that was translated before, or if it was translated by Writing Tools. Apps don’t use it until someone approves it. If you aren’t sure about a translation, press ⌘U to mark it.

## Check a translation

Problems are shown below the field while you type, such as a missing `{name}`, a space at the end, or a word that the glossary translates differently. To use your own glossary, choose *File › Choose Glossary…*.

## Use what was translated before

*Suggestions* shows similar texts from this file and others nearby in the same language. Click one to use it, or press ⌘1 to ⌘3.

## Translate with Writing Tools

- To translate one text, press ⌘T.
- To translate all untranslated texts, choose *Translation › Translate Untranslated*. If several texts are selected, only those are translated.
- To check the spelling and grammar of a translation, choose *Translation › Proofread*.

This requires a provider, which you choose in *Settings › General › Writing Tools*. You’re asked before anything is sent to it. What it translates is marked as *Needs Work* until you approve it.

## Hand over to an agent

Choose *Translation › Hand Over to Agent…* to have a coding agent work on the file. Agents opens with a message that describes what to do. You can change it before you send it.

## Update a translation

If the app has new texts, choose *File › Update from Template…*, and choose its new POT file. Translations that still fit are kept, and those of similar texts are marked as *Needs Work*. For apps written in Rust with the macros of BYO/OS, you can choose *Update from Source Code…* instead.

## Work faster with the keyboard

| | |
|---|---|
| Approve and continue | ⌘↩ |
| Next or previous text | ⌘↓ or ⌘↑ |
| Next or previous unfinished text | ⌘J or ⇧⌘J |
| Copy the original | ⌘B |
| Needs work | ⌘U |
| Suggest a translation | ⌘T |
| Use a suggestion | ⌘1 to ⌘3 |
| Search | ⌘F |
