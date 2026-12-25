# app: gallery
# A dragged item goes where it is dropped, with the text that was typed in it, and is still the one that is open.
click("Pages")
click("Automation")
click("Wait 2")
replace("500", "750")
# The first one is its title, beside the list.
press("Wait 2", 1)
glide("Open 1")
shot("dragging")
release()
find("Wait 1")
find("Open 2")
find("Time")
key("ctrl+s")
until(lambda: [each["action"] for each in settings()["actions"]] == ["wait", "open"], "the order is saved")
until(lambda: settings()["actions"][0]["time"] == 750, "with what was typed")
# Dropped beside the list, it stays.
press((430, 366))
glide((330, 700))
release()
find("Wait 1")
find("Open 2")
