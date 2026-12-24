# app: gallery
# With a name that is typed and not saved, the window asks before it closes. Cancel keeps it, "Save and close" saves it.
SAVE_AND_CLOSE = 783  # White on black, which OCR misses.
click("Pages")
click("Account")
replace(beside("Name", 1000), "Ada")
close_window()
find("Save your changes?")
click("Cancel")
gone("Save your changes?")
find("Ada")
find("1 unsaved change")
assert settings()["account"]["name"] == "desk"
close_window()
click(beside("Cancel", SAVE_AND_CLOSE))
closed()
assert settings()["account"]["name"] == "Ada"
