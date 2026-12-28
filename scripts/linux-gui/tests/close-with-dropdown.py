# app: gallery
# A window closes without an error while a dropdown is open.
click("Pages")
click("General")
click("German")
find("French")
shot("open")
close_window()
closed()
