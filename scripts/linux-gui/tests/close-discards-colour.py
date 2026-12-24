# app: gallery
# A short colour code that wasn't entered is gone after "Discard and close".
SWATCH, CODE = (707, 412), (850, 806)
before = settings_text()
click("Pages")
click("Appearance")
click(SWATCH)
find("Palette")
replace(CODE, "#0f0")
close_window()
click("Discard and close")
closed()
assert settings_text() == before
