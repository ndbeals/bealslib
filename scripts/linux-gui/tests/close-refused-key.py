# app: gallery
# A refused map key asks too, and "Save and close" can't save it: the window stays, with the reason. "Discard and close"
# leaves the file as it was.
SAVE_AND_CLOSE = 783  # White on black, which OCR misses.
before = settings_text()
click("Pages")
click("Sound")
click("Add")
type_text("music")
key("Return")
find("There is one with this name already")
close_window()
click(beside("Cancel", SAVE_AND_CLOSE))
gone("Save your changes?")
find("1 setting needs fixing")
find("There is one with this name already")
assert settings_text() == before
close_window()
click("Discard and close")
closed()
assert settings_text() == before
