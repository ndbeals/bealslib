# app: widget-gallery
# A shortcut that is recorded, and held down for a while, does nothing else: not what it does in the text field before.
scroll_to("Fields, sliders, key recorders", (12, 500))
# The heading has these words too.
FIELD = beside("key recorders", 320, 1)
replace(beside("text fields", 230), "now typed")
# A caret is read as a letter: away from the word.
key("Home")
find("typed")
click(FIELD)
find("Press the keys")
key("Escape")
gone("Press the keys")
click(FIELD)
key("ctrl+z", held_for=1.5)
gone("Press the keys")
find("typed")
shot("recorded")
# The text field has the focus again, and there it does undo.
key("ctrl+z")
gone("typed")
