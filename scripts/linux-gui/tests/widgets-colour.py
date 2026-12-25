# app: widget-gallery
# The same with the picker of beals-widgets, and a colour that is dragged.
SWATCH, CODE, AREA = (706, 391), (940, 539), (840, 431)
click("Plain")
scroll(1000, (12, 500))
click("Appearance")
click(SWATCH)
# The code of the panel, below that of the field and of the pane: the panel takes no click before it is drawn.
find("#3B82F6", 2)
replace(CODE, "#0f0")
find("1 unsaved change")
key("ctrl+s")
until(lambda: settings()["look"]["accent"] == "#00ff00", "Ctrl+S saves the code")
gone("1 unsaved change")
drag(AREA, (760, 500))
find("1 unsaved change")
key("ctrl+s")
until(lambda: settings()["look"]["accent"] != "#00ff00", "Ctrl+S saves the dragged colour")
shot("dragged")
