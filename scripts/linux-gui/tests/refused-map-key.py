# app: gallery
# A key that is there already is kept with its reason, and holds up saving from another page.
click("Pages")
click("Sound")
click("Add")
type_text("music")
key("Return")
find("There is one with this name already")
click("General")
key("ctrl+s")
find("1 setting needs fixing")
click("Sound")
find("There is one with this name already")
find("music", 1)  # The first is the entry that has the name.
click("Discard")
gone("There is one with this name already")
