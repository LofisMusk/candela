//! Candela for Linux: the server's web app in windows of the system's web view
//! (WebKitGTK), with a thin GTK shell around it (docs/architecture.md, "Desktop
//! apps").

#![forbid(unsafe_code)]

mod app;
mod connect;
mod web;
mod window;

use gtk::glib;

fn main() -> glib::ExitCode {
    let mut args: Vec<String> = std::env::args().collect();
    // Loads a page with the bridge and quits; for CI (see AGENTS.md).
    let smoke = args.iter().any(|a| a == "--smoke");
    args.retain(|a| a != "--smoke");
    app::run(&args, smoke)
}
