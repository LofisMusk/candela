//! Candela for Linux. So far with generated bars.

mod bench;
mod chart_view;
mod dialogs;
mod drawing_bar;
mod format;
mod generated;
mod header;
mod host;
mod icon;
mod input;
mod panel;
mod sample;
mod search;
mod settings;
mod shell;
mod shortcuts;
mod style;
mod tools;
mod watchlist;
mod widgets;

use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use shell::Shell;

const APP_ID: &str = "io.github.lofismusk.Candela";

fn activate(app: &adw::Application, bench: Option<Duration>) {
    // Started a second time: there is only one Candela.
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let shell = Shell::new(app);
    if let Some(time) = bench {
        bench::run(&shell.view, shell.chart.clone(), time);
    }
    shell.window.present();
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bench = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => None,
        ["--bench", seconds] => match seconds.parse() {
            Ok(seconds) => Some(Duration::from_secs(seconds)),
            Err(_) => return usage(),
        },
        _ => return usage(),
    };
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            style::install(&display);
        }
    });
    app.connect_activate(move |app| activate(app, bench));
    app.run_with_args::<&str>(&[])
}

fn usage() -> glib::ExitCode {
    eprintln!("candela-linux [--bench SECONDS]");
    glib::ExitCode::FAILURE
}
