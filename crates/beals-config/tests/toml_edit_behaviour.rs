//! Checks how `toml_edit` writes unchanged text. The tests of editing it are next to the code that
//! does that, in `src/patch/trivia.rs`.

use toml_edit::DocumentMut;

/// The profile from the design's *A profile* section.
const DOC: &str = r##"version = 1
name = "Counter-Strike 2"
parent = "default"          # absent only in default.toml; default.toml may not have one
auto_switch = true          # false: trigger #5, never activated by an app link
apps = [
  'C:\Games\Steam\steamapps\common\Counter-Strike Global Offensive\',   # folder: trailing \
  'cs2.exe',                                                           # file name only
]
mice = {
  g502-lightspeed = {
    dpi = { stages = { 1 = 400, 2 = 800, 3 = 1600 }, default_stage = 2, shift = 400 },
    report_rate = 1000,
    lighting = {
      primary = { effect = "fixed", rgb = "#ff4000" },
      logo = { effect = "off" },
    },
    buttons = { g6 = { type = "key", key = "F16" } },
  },
}
"##;

#[test]
fn unchanged_text_round_trips() {
    assert_eq!(DOC.parse::<DocumentMut>().unwrap().to_string(), DOC);
}

#[test]
fn crlf_is_written_as_lf() {
    let crlf = DOC.replace('\n', "\r\n");
    assert_eq!(crlf.parse::<DocumentMut>().unwrap().to_string(), DOC);
}
