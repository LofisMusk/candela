//! Small dialogs of the window.

use adw::prelude::*;

/// Asks before removing all drawings; there is no undo yet. `unknown`: how many of them this
/// version cannot show.
pub fn confirm_removal(
    parent: &impl IsA<gtk::Widget>,
    count: usize,
    unknown: usize,
    remove: impl Fn() + 'static,
) {
    let mut body = match count {
        1 => "The drawing on this symbol will be removed.".to_owned(),
        n => format!("The {n} drawings on this symbol will be removed."),
    };
    if unknown > 0 {
        body += &format!(" {unknown} of them cannot be shown by this version of Candela.");
    }
    let dialog = adw::AlertDialog::new(Some("Remove all drawings?"), Some(&body));
    dialog.add_responses(&[("cancel", "Cancel"), ("remove", "Remove")]);
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("remove"), move |_, _| remove());
    dialog.present(Some(parent));
}

/// Asks before signing out with changes the server does not have.
pub async fn confirm_sign_out(parent: &impl IsA<gtk::Widget>) -> bool {
    let body = "The server does not have your last changes to the watchlist, the chart or the \
                drawings. They stay on this computer and are sent when you sign in here again.";
    let dialog = adw::AlertDialog::new(Some("Sign out with unsent changes?"), Some(body));
    dialog.add_responses(&[("cancel", "Cancel"), ("sign-out", "Sign Out")]);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.choose_future(Some(parent)).await == "sign-out"
}

/// Edits the text of a note; `done` gets the new one.
pub fn edit_text(parent: &impl IsA<gtk::Widget>, text: &str, done: impl Fn(String) + 'static) {
    let buffer = gtk::TextBuffer::builder().text(text).build();
    buffer.select_range(&buffer.start_iter(), &buffer.end_iter());
    let editor = gtk::TextView::builder()
        .buffer(&buffer)
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    let frame = gtk::ScrolledWindow::builder()
        .css_classes(["card"])
        .min_content_height(110)
        .child(&editor)
        .build();
    let dialog = adw::AlertDialog::new(Some("Text"), None);
    dialog.set_extra_child(Some(&frame));
    dialog.set_focus(Some(&editor));
    dialog.add_responses(&[("cancel", "Cancel"), ("save", "Save")]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("save"), move |_, _| {
        done(
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .into(),
        );
    });
    dialog.present(Some(parent));
}

pub fn about(parent: &impl IsA<gtk::Widget>) {
    adw::AboutDialog::builder()
        .application_name("Candela")
        .version(env!("CARGO_PKG_VERSION"))
        .developer_name("LofisMusk")
        .website("https://github.com/LofisMusk/candela")
        .build()
        .present(Some(parent));
}
