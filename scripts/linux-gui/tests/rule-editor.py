# app: widget-gallery
# A value is taken at every letter, and a text without lists at Enter or when it is left, as the diagram below shows. A
# checkbox picks its row.
click("Plain")
scroll_to("Pickers and rules", (12, 500))
click(beside("Firefox", 759))
find("2 selected")
replace("Mail", "Inbox")
find("Inbox", 1)
# To the diagram's part of the text: the field, which is the first, shows what is typed in any case.
scroll(4, (12, 500))
replace("monitor.width", "monitor.height > 900")
key("Return")
find("monitor.height > 900", 1)
replace("monitor.height", "monitor.width > 500")
click(beside("these conditions", 700))
find("monitor.width > 500", 1)
click("Group")
find("these conditions", 1)
shot("grown")
