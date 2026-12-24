# app: gallery
# What is typed and not entered is unsaved, is saved by Ctrl+S, and is gone after Discard.
click("Pages")
click("Account")
name = beside("Name", 1000)
replace(name, "Ada")
find("1 unsaved change")
key("ctrl+s")
until(lambda: settings()["account"]["name"] == "Ada", "Ctrl+S saves the name")
gone("1 unsaved change")
replace(name, "Bob")
click("Discard")
gone("1 unsaved change")
find("Ada")
assert settings()["account"]["name"] == "Ada"
# Nothing is unsaved, so the window closes without a question.
close_window()
closed()
