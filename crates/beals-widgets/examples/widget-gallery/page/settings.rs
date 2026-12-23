//! A settings page of `beals-gui`, drawn with the widgets.

#[path = "../../../../beals-gui/examples/gallery/sample.rs"]
mod sample;

use std::fs;

use beals_gui::settings::{self, FileStore, Form, Preset, SettingsView};
use gpui_kit::{App, AppContext, Entity, IntoElement, ParentElement, Styled, Window, div, px};
use sample::{START, Sample, controls};
use tempfile::TempDir;

use super::{Paper, group};

pub struct Settings {
    view: Entity<SettingsView>,
    /// Of the file that the page edits. It goes with the window.
    _folder: TempDir,
}

impl Settings {
    pub fn new(window: &mut Window, cx: &mut App) -> Settings {
        settings::init(cx);
        let folder = tempfile::tempdir().expect("a temp folder");
        let path = folder.path().join("settings.toml");
        fs::write(&path, START).expect("the folder is writable");
        let store = FileStore::<Sample>::open("beals-widgets-gallery", path).expect("START opens");
        let form = cx.new(|_| Form::new(store));
        let controls = controls().with_widgets();
        Settings {
            view: cx.new(|cx| SettingsView::new(&form, controls, Preset::Desktop, window, cx)),
            _folder: folder,
        }
    }

    pub fn section(&self, paper: Paper) -> impl IntoElement + use<> {
        let page = div().h(px(700.)).border_1().border_color(paper.line);
        group("A settings page").child(page.child(self.view.clone()))
    }
}
