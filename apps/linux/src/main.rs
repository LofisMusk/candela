//! Candela for Linux. So far a window with a chart of generated bars.

mod bench;
mod chart_view;
mod host;
mod sample;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use candela_chart::{Chart, ThemeKind};
use gtk::glib;

use chart_view::ChartView;

const APP_ID: &str = "io.github.lofismusk.Candela";

fn build(app: &adw::Application, bench: Option<Duration>) {
    // Started a second time: there is only one Candela.
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let mut chart = Chart::new(800.0, 600.0, 1.0);
    chart.set_title("SAMPLE · 1h");
    chart.set_bars(sample::bars(10_000));
    let style = adw::StyleManager::default();
    chart.set_theme(if style.is_dark() {
        ThemeKind::Dark
    } else {
        ThemeKind::Light
    });
    let chart = Rc::new(RefCell::new(chart));
    let view = ChartView::new(chart.clone());

    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&view));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Candela")
        .default_width(1280)
        .default_height(800)
        .content(&content)
        .build();
    if let Some(time) = bench {
        bench::run(&view, chart, time);
    }
    window.present();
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
    app.connect_activate(move |app| build(app, bench));
    app.run_with_args::<&str>(&[])
}

fn usage() -> glib::ExitCode {
    eprintln!("candela-linux [--bench SECONDS]");
    glib::ExitCode::FAILURE
}
