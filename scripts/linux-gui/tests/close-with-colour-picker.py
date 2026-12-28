# app: gallery
# A window closes without an error while a colour picker is open.
SWATCH = (707, 412)
click("Pages")
click("Appearance")
click(SWATCH)
find("Palette")
shot("open")
close_window()
closed()
