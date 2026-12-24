---
name: linux-gui
description: "Drive the galleries of beals-gui and beals-widgets, or any Linux program you built, in a real window on a desktop in Docker: click, type, take screenshots, and script GUI tests. Use to try or look at a UI change, to reproduce a UI bug by hand, or to write, run or fix a test in scripts/linux-gui/tests."
---

# The Linux GUI desktop

`mise run gui` lists the commands. They build the app and the image themselves, and act on a desktop inside a container: the
user's desktop and files stay out of it, so run them freely.

The words you drive it with are the public functions of `scripts/linux-gui/driver.py`. Read their docstrings first: a test and `do`
have the same ones, and nothing else needs importing.

## Try something in an open app

1. `mise run gui open` (or `open widget-gallery`, or `open <path> [arguments]` for another program, which gets no network and no files of yours). Done when it says that the app is open. After a change to the Rust code, `open` again:
   it rebuilds, and starts with a fresh settings file.
2. `mise run gui do 'see()'` prints every text with its place. Act by those texts.
3. `mise run gui do '<python>'`, several lines at once if you know them. The app keeps its state between calls. Each call ends with a picture,
   `target/linux-gui/session/last.png`; `shot("name")` takes one in between. **Look at the picture** with the Read tool: OCR reads
   texts and misses icons, colours, focus rings and layout.
4. Check what was saved with `settings()`, and not only what the page shows.
5. `mise run gui close`.

Quotes in the Python: give it on stdin (`mise run gui do <<'E'`).

## Write a test

1. Go through it once in an open app, until each step and its outcome is known.
2. Write `scripts/linux-gui/tests/<what-is-tested>.py`: first line `# app: gallery` (or `widget-gallery`), then a comment with the rule in
   one sentence, then the steps. `refused-number.py` is the pattern. Every test has a fresh app.
3. After each action that matters, expect its outcome: `find` (waits for a text), `gone` (waits until it left),
   `until(lambda: settings()[...] == ..., "what should happen")` for the file, which is written a moment after a save.
4. **See it red**: run it with the fix taken out, or with a wrong expectation. A test that never failed proves nothing.
5. `mise run gui test <name>` is green, then `mise run gui test` for all.

What a `cargo` test can show belongs in `crates/*/src`: it is faster, and CI runs it. Here goes what needs the real thing: focus, popups,
scrolling, drags, the wheel, the kit's own widgets.

## When a text isn't found, or the wrong one is clicked

- `find` takes whole words in any case, and `nth` counts from the top of the window, buttons at its top included. "Light" is also in the
  description "Light or dark.": pass a longer text or an `nth`.
- A control without a text (a switch, a swatch, an arrow): `beside("Its label", x)`, or a point read from a picture. Name such points
  at the top of the test.
- OCR misses white text on a black button, such as "Save and close": click it with `beside("Cancel", x)`. It reads a caret as a letter.
- OCR garbles dim or small text, and joins or splits words at times. Compare with `see()`, and choose a clearer text nearby.
- Off the screen: `scroll_to` a heading. In `widget-gallery` scroll at the left edge, `(12, 500)`, as widgets under the pointer scroll themselves.
- A failed test leaves `failed.png`, `app.log` and `sway.log` in `target/linux-gui/<test>/`.
