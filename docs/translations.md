# Translations

The texts are in `po`, in the format of gettext: `neutrino-rs.pot` has the English ones, `<code>.po` each language.
They are built into the program.

## Correcting or completing a language

No programming is needed. Open the `.po` file with [Poedit](https://poedit.net) or any text editor and send the changed
file as a pull request or in an issue.

- `{name}` is replaced by a value. It stays as it is, but may stand anywhere in the text.
- `\n` is a new line. The screen is small: a text should not be much longer than the English one.
- What counts something has a text for each form of the language, with the number as `{n}`.
- `#:` names the source files that use a text. Where it is missing, the key in `msgctxt` tells what it belongs to.
- A text marked `fuzzy` is shown in English. Take the mark away when the translation is right.

Nobody who speaks it has read all of a language yet. What sounds odd probably is: corrections are welcome.

To try a text without building, write `key text` into `/var/tuxbox/locale/<language>.locale`, for example
`messagebox.yes Jawohl` into `deutsch.locale`. These files go before what is built in.
Over ssh that directory of a box is `/mnt/storage/neutrino/var/tuxbox/locale`. Choose the language again to read them.

## Changing an English text, or adding one

1. Change `po/neutrino-rs.pot`. The key is the `msgctxt`; `#.` is a hint for translators.
2. `tools/texts` brings every language up to date and marks what has to be looked at again. `tools/check` fails without it.
3. Translate. German, Dutch and Slovak are always complete, a test sees to that; the others follow before
   each version.

In the code `Texts::get` takes a text, `Texts::with` one with values and `Texts::count` the one that goes with a number.

## Adding a language

1. Copy the first entry of `po/de.po` into `po/<code>.po`, with the code and the `Plural-Forms` of the language, and run
   `tools/texts`.
2. Add it to `LANGUAGES` in `crates/locale/src/languages.rs`.
