//! Candela for Linux.

mod account;
mod bench;
mod chart_view;
mod dialogs;
mod documents;
mod drawing_bar;
mod drawings;
mod format;
mod generated;
mod header;
mod host;
mod icon;
mod input;
mod keyring;
mod live;
mod panel;
mod sample;
mod search;
mod settings;
mod shell;
mod shortcuts;
mod style;
mod task;
mod tools;
mod watchlist;
mod widgets;

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};

use shell::Shell;

const APP_ID: &str = "io.github.lofismusk.Candela";

const USAGE: &str = "candela-linux [--demo | --bench SECONDS]
  --demo            generated bars, no server
  --bench SECONDS   pans a chart of generated bars and prints what a frame costs";

/// What to do at the start.
enum Start {
    Normal,
    Demo,
    Bench(Duration),
    /// The browser opened a link of ours.
    Link(String),
}

fn parse(args: &[&str]) -> Option<Start> {
    match args {
        [] => Some(Start::Normal),
        ["--demo"] => Some(Start::Demo),
        ["--bench", seconds] => {
            let seconds = seconds.parse().ok()?;
            Some(Start::Bench(Duration::from_secs(seconds)))
        }
        [link] if link.starts_with(account::CALLBACK) => Some(Start::Link((*link).to_owned())),
        _ => None,
    }
}

fn start(app: &adw::Application, open: &RefCell<Weak<Shell>>, start: Start) {
    let running = open.borrow().upgrade();
    let shell = running.unwrap_or_else(|| {
        let demo = matches!(start, Start::Demo | Start::Bench(_));
        let shell = Shell::new(app, demo);
        if let Start::Bench(time) = start {
            bench::run(&shell.view, shell.chart.clone(), time);
        }
        open.replace(Rc::downgrade(&shell));
        shell
    });
    if let Start::Link(link) = start {
        shell.account.callback(link);
    }
    shell.window.present();
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if parse(&args.iter().map(String::as_str).collect::<Vec<_>>()).is_none() {
        eprintln!("{USAGE}");
        return glib::ExitCode::FAILURE;
    }
    // One Candela per user: a second start hands its arguments over to the first and ends.
    // Two at a time would end the session (see `keyring.rs`).
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            style::install(&display);
        }
    });
    let open = RefCell::new(Weak::new());
    app.connect_command_line(move |app, line| {
        let args = line.arguments();
        let args: Vec<_> = args.iter().skip(1).filter_map(|a| a.to_str()).collect();
        start(app, &open, parse(&args).unwrap_or(Start::Normal));
        glib::ExitCode::SUCCESS
    });
    app.run()
}
