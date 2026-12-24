# app: gallery
# A text that is no number says why, turns off Save, and is given up by Discard.
click("Pages")
replace("150", "abc")
key("Return")
find("Not a whole number")
find("1 setting needs fixing")
key("ctrl+s")
shot("refused")
assert settings()["general"]["delay"] == 150
click("Discard")
gone("Not a whole number")
find("150")
