# app: gallery
# A window closes without an error while a menu is open.
click("Pages")
click("Automation")
click("Add")
find("Wait", 1)
shot("open")
close_window()
closed()
