# app: gallery
# A short colour code that wasn't entered is saved by "Save and close".
SWATCH, CODE = (707, 412), (850, 806)
SAVE_AND_CLOSE = 783  # White on black, which OCR misses.
click("Pages")
click("Appearance")
click(SWATCH)
find("Palette")
replace(CODE, "#0f0")
close_window()
find("Save your changes?")
shot("asked")
click(beside("Cancel", SAVE_AND_CLOSE))
closed()
assert settings()["look"]["accent"] == "#00ff00"
