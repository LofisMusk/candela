//! What every window shares: one network session (cookies, storage, cache), one
//! set of settings and one user content manager with the bridge, so the windows
//! share the session as tabs of a browser do.

use std::path::PathBuf;

use candela_linux::bridge;
use gtk::glib;
use webkit::{
    CookiePersistentStorage, HardwareAccelerationPolicy, NetworkSession, Settings,
    UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime, WebView,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The `WebKitFeature` that turns WebGPU on, where this WebKitGTK has it.
const WEBGPU_FEATURES: [&str; 2] = ["WebGPUEnabled", "WebGPU"];

pub struct Web {
    pub session: NetworkSession,
    pub settings: Settings,
    pub content: UserContentManager,
    /// Wraps every message of `candelaShell.post` (see `bridge`).
    pub token: String,
    /// Whether the WebGPU feature was found and turned on.
    pub webgpu: bool,
}

impl Web {
    /// `ephemeral`: nothing is written to disk (the smoke test).
    pub fn new(ephemeral: bool) -> Web {
        let session = if ephemeral {
            NetworkSession::new_ephemeral()
        } else {
            persistent_session()
        };
        let settings = Settings::new();
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Always);
        settings.set_enable_webgl(true);
        settings.set_enable_fullscreen(true);
        settings.set_enable_back_forward_navigation_gestures(false);
        settings.set_javascript_can_open_windows_automatically(false);
        settings.set_enable_developer_extras(cfg!(debug_assertions));
        settings.set_user_agent_with_application_details(Some("CandelaDesktop"), Some(VERSION));
        let webgpu = enable_webgpu(&settings);

        let token = glib::uuid_string_random().to_string();
        let content = UserContentManager::new();
        content.add_script(&UserScript::new(
            &bridge::script(&token),
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        content.register_script_message_handler(bridge::HANDLER, None);
        Web {
            session,
            settings,
            content,
            token,
            webgpu,
        }
    }

    /// A web view of a new window. `related`: the view whose `window.open` it
    /// answers, whose web process and session it shares.
    pub fn view(&self, related: Option<&WebView>) -> WebView {
        let builder = WebView::builder()
            .settings(&self.settings)
            .user_content_manager(&self.content)
            .hexpand(true)
            .vexpand(true);
        match related {
            Some(related) => builder.related_view(related),
            None => builder.network_session(&self.session),
        }
        .build()
    }
}

/// Data in `~/.local/share/candela/web`, cache in `~/.cache/candela/web`.
fn persistent_session() -> NetworkSession {
    let data: PathBuf = glib::user_data_dir().join("candela").join("web");
    let cache: PathBuf = glib::user_cache_dir().join("candela").join("web");
    let session = NetworkSession::new(
        Some(&data.to_string_lossy()),
        Some(&cache.to_string_lossy()),
    );
    // Cookies are kept in memory unless told where to go.
    if let Some(cookies) = session.cookie_manager()
        && std::fs::create_dir_all(&data).is_ok()
    {
        cookies.set_persistent_storage(
            &data.join("cookies.sqlite").to_string_lossy(),
            CookiePersistentStorage::Sqlite,
        );
    }
    session
}

/// WebGPU is a feature flag in WebKitGTK, off by default and missing in older
/// versions; the chart draws with WebGL2 without it. `CANDELA_WEBGPU=0` keeps it
/// off, for a driver it does not work with.
fn enable_webgpu(settings: &Settings) -> bool {
    if std::env::var_os("CANDELA_WEBGPU").is_some_and(|v| v == "0") {
        return false;
    }
    let Some(features) = Settings::all_features() else {
        return false;
    };
    let mut found = false;
    for i in 0..features.length() {
        let Some(feature) = features.get(i) else {
            continue;
        };
        if feature
            .identifier()
            .is_some_and(|id| WEBGPU_FEATURES.contains(&id.as_str()))
        {
            settings.set_feature_enabled(&feature, true);
            found = true;
        }
    }
    found
}

/// Opens `uri` in the default browser (or mail program for `mailto:`).
pub fn open_outside(uri: &str, parent: Option<&gtk::Window>) {
    let scheme = uri.split(':').next().unwrap_or("").to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "mailto") {
        return;
    }
    gtk::UriLauncher::new(uri).launch(parent, gtk::gio::Cancellable::NONE, |result| {
        if let Err(error) = result {
            eprintln!("candela: could not open a link: {error}");
        }
    });
}
