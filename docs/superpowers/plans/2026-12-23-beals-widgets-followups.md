# beals-widgets: known issues

- **Nobody has compared the looks by eye.** The tests hold sizes and colours to the apps' numbers. `cargo run -p beals-widgets --example widget-gallery` shows both looks and the plain one,
  and marks what the owner has to judge: PCPanel-rs's checkbox and the shadow of its notices.
- Not compiled or run on Windows or macOS (there the crate is empty).
- PCPanel-rs's look has parts that the app doesn't: a checkbox (made up from its switch), keyboard focus on its buttons, lists and sliders, and an icon in a text field.
- A part that a look gives no size is drawn with none, and only the log says so ("can't render at a zero size"). An app that starts to use a new part looks at that part's fields in its style.
- PCPanel-rs's notice can't have its stronger shadow: gpui-kit 1.1 sets its own on every frame.
- The plain look in the gallery is the dark one only.
- Stays in the apps: what the migration notes list, and all that knows a device.
