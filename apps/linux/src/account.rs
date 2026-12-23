//! The page shown while nobody is signed in: address of the server, password or passkey.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use candela_client::{
    Client, ClientConfig, Error, PasskeyScreen, PasskeySignIn, Result, ServerUrl, SessionEvents,
    User,
};
use gtk::{gio, glib};

use crate::documents::Documents;
use crate::keyring::Keyring;
use crate::task::{Task, backoff};

/// The redirect of a passkey sign-in starts with this; the desktop file registers the scheme.
pub const CALLBACK: &str = "candela://auth";

pub struct Account {
    pub root: adw::ToolbarView,
    pages: gtk::Stack,
    server: adw::EntryRow,
    name: adw::EntryRow,
    password: adw::PasswordEntryRow,
    message: gtk::Label,
    waiting: gtk::Label,
    /// The client of the address entered last. Kept, since two clients must not use one
    /// session.
    client: RefCell<Option<Client>>,
    /// The passkey sign-in the browser is busy with.
    passkey: RefCell<Option<(Client, PasskeySignIn)>>,
    task: RefCell<Option<Task>>,
    /// Since the start of the attempt: that the session could not be stored is known before
    /// the user is signed in.
    events: RefCell<Option<SessionEvents>>,
    ready: Box<dyn Fn(Client, User, SessionEvents, Documents)>,
}

fn button(label: &str, classes: &[&str]) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .css_classes(classes)
        .build()
}

fn secondary(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["secondary"])
        .build()
}

/// A column in the middle of the page.
fn page(children: &[&gtk::Widget]) -> gtk::ScrolledWindow {
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .valign(gtk::Align::Center)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    for child in children {
        column.append(*child);
    }
    let clamp = adw::Clamp::builder()
        .maximum_size(380)
        .child(&column)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamp)
        .build()
}

impl Account {
    /// `ready` gets the client once someone is signed in.
    pub fn new(ready: impl Fn(Client, User, SessionEvents, Documents) + 'static) -> Rc<Self> {
        let title = gtk::Label::builder()
            .label("Sign in to Candela")
            .css_classes(["title-2"])
            .build();
        let server = adw::EntryRow::builder()
            .title("Server, e.g. candela.example.org")
            .input_purpose(gtk::InputPurpose::Url)
            .build();
        let name = adw::EntryRow::builder().title("Username or email").build();
        let password = adw::PasswordEntryRow::builder().title("Password").build();
        let form = adw::PreferencesGroup::new();
        form.add(&server);
        form.add(&name);
        form.add(&password);
        let message = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .css_classes(["price-down"])
            .visible(false)
            .build();
        let sign_in = button("Sign in", &["suggested-action"]);
        let passkey = button("Sign in with a passkey", &[]);
        let other = button("Create an account or reset the password", &["flat"]);
        other.set_tooltip_text(Some("Opens the server's web page"));
        let form = page(&[
            title.upcast_ref(),
            form.upcast_ref(),
            message.upcast_ref(),
            sign_in.upcast_ref(),
            passkey.upcast_ref(),
            other.upcast_ref(),
        ]);

        let waiting = secondary("");
        let spinner = gtk::Spinner::builder().spinning(true).build();
        let cancel = button("Cancel", &[]);
        cancel.set_halign(gtk::Align::Center);
        let wait = page(&[
            spinner.upcast_ref(),
            waiting.upcast_ref(),
            cancel.upcast_ref(),
        ]);

        let pages = gtk::Stack::new();
        pages.add_named(&form, Some("form"));
        pages.add_named(&wait, Some("wait"));
        let root = adw::ToolbarView::builder().content(&pages).build();
        root.add_top_bar(&adw::HeaderBar::new());

        let account = Rc::new(Self {
            root,
            pages,
            server,
            name,
            password,
            message,
            waiting,
            client: RefCell::default(),
            passkey: RefCell::default(),
            task: RefCell::default(),
            events: RefCell::default(),
            ready: Box::new(ready),
        });
        let on = |f: fn(&Rc<Self>)| {
            let this = Rc::downgrade(&account);
            move || {
                if let Some(account) = this.upgrade() {
                    f(&account);
                }
            }
        };
        let submit = on(Self::sign_in);
        sign_in.connect_clicked(move |_| submit());
        let submit = on(Self::sign_in);
        account.password.connect_entry_activated(move |_| submit());
        let submit = on(Self::sign_in_with_passkey);
        passkey.connect_clicked(move |_| submit());
        let open = on(Self::open_web_page);
        other.connect_clicked(move |_| open());
        let stop = on(|account| account.show_form(""));
        cancel.connect_clicked(move |_| stop());
        account
    }

    /// Goes on with the session of the last time, if there is one.
    pub fn start(self: &Rc<Self>, server: &str) {
        self.server.set_text(server);
        if server.is_empty() {
            self.show_form("");
            return;
        }
        self.run("Connecting…", |account| async move {
            let client = account.client()?;
            let mut failures = 0;
            loop {
                match client.resume().await {
                    Ok(Some(user)) => return account.finish(client, user).await,
                    Ok(None) => {
                        account.show_form("");
                        return Ok(());
                    }
                    // Offline is not signed out.
                    Err(e) if e.is_transient() => {
                        failures += 1;
                        let text = format!("{}\nTrying again…", sentence(&e));
                        account.waiting.set_label(&text);
                        glib::timeout_future(backoff(failures, e.retry_after_secs())).await;
                    }
                    Err(e) => return Err(e),
                }
            }
        });
    }

    /// Shows the form with a message, or without one.
    pub fn show_form(&self, message: &str) {
        self.passkey.take();
        self.message.set_label(message);
        self.message.set_visible(!message.is_empty());
        self.pages.set_visible_child_name("form");
        let empty = |row: &adw::EntryRow| row.text().is_empty();
        if empty(&self.server) {
            self.server.grab_focus();
        } else if empty(&self.name) {
            self.name.grab_focus();
        } else {
            self.password.grab_focus();
        }
        // Last: this can be called from the task itself.
        self.task.take();
    }

    /// The redirect of a passkey sign-in, passed on by the browser. Anyone can open such a
    /// link, so the client checks that it answers our attempt.
    pub fn callback(self: &Rc<Self>, url: String) {
        let Some((client, attempt)) = self.passkey.borrow().clone() else {
            return;
        };
        self.run("Signing in…", |account| async move {
            match client.finish_passkey_sign_in(attempt, url).await {
                Ok(user) => account.finish(client, user).await,
                Err(Error::UnexpectedCallback) => {
                    account.waiting.set_label(IN_BROWSER);
                    Ok(())
                }
                Err(e) => Err(e),
            }
        });
    }

    fn sign_in(self: &Rc<Self>) {
        let (name, password) = (self.name.text(), self.password.text());
        if name.trim().is_empty() || password.is_empty() {
            self.show_form("Enter your username and password.");
            return;
        }
        self.run("Signing in…", |account| async move {
            let client = account.client()?;
            // Says so when the address is right but something else answers there.
            client.server_info().await?;
            let user = client
                .sign_in(name.trim().to_owned(), password.into())
                .await?;
            account.finish(client, user).await
        });
    }

    fn sign_in_with_passkey(self: &Rc<Self>) {
        self.run("Connecting…", |account| async move {
            let client = account.client()?;
            client.server_info().await?;
            if !client.passkeys_available().await? {
                account.show_form("This server has no passkeys. Use your password.");
                return Ok(());
            }
            let attempt = client.begin_passkey_sign_in(PasskeyScreen::SignIn)?;
            account.open(&attempt.url());
            account.passkey.replace(Some((client, attempt)));
            account.waiting.set_label(IN_BROWSER);
            Ok(())
        });
    }

    fn open_web_page(self: &Rc<Self>) {
        match ServerUrl::parse(self.server.text().into()) {
            Ok(server) => self.open(server.as_str()),
            Err(e) => self.show_form(&sentence(&e)),
        }
    }

    fn open(self: &Rc<Self>, url: &str) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let this = Rc::downgrade(self);
        gtk::UriLauncher::new(url).launch(window.as_ref(), gio::Cancellable::NONE, move |done| {
            if let (Err(e), Some(account)) = (done, this.upgrade()) {
                account.show_form(&format!("The browser did not open: {}", e.message()));
            }
        });
    }

    /// The client, whether or not someone is signed in yet.
    pub fn client_in_use(&self) -> Option<Client> {
        self.client.borrow().clone()
    }

    /// Whether an attempt to sign in or to resume is under way.
    pub fn is_waiting(&self) -> bool {
        self.pages.visible_child_name().as_deref() == Some("wait")
    }

    /// The client for the address in the form, for one attempt to sign in.
    fn client(&self) -> Result<Client> {
        let server = ServerUrl::parse(self.server.text().into())?;
        let mut kept = self.client.borrow_mut();
        if let Some(client) = kept.as_ref().filter(|c| *c.server() == server) {
            self.events.replace(Some(client.session_events()));
            return Ok(client.clone());
        }
        let client = Client::new(ClientConfig {
            server,
            user_agent: format!("Candela/{} (Linux)", env!("CARGO_PKG_VERSION")),
            token_store: Arc::new(Keyring),
            // Not the cache: changes made without a connection wait there.
            data_dir: Some(glib::user_data_dir().join("candela")),
        })?;
        if let Some(old) = kept.replace(client.clone()) {
            glib::spawn_future_local(async move { old.shut_down().await });
        }
        self.events.replace(Some(client.session_events()));
        Ok(client)
    }

    /// Someone is signed in; the chart opens once their documents are there.
    async fn finish(&self, client: Client, user: User) -> Result<()> {
        self.passkey.take();
        self.password.set_text("");
        self.name.set_text(&user.username);
        let documents = Documents::open(&client, |reason| {
            let text = format!("Your chart cannot be loaded: {reason}\nTrying again…");
            self.waiting.set_label(&text);
        });
        let documents = documents.await?;
        let events = self.events.take();
        let events = events.unwrap_or_else(|| client.session_events());
        (self.ready)(client, user, events, documents);
        Ok(())
    }

    /// Shows `text` while `work` runs, and its error in the form.
    fn run<F>(self: &Rc<Self>, text: &str, work: impl FnOnce(Rc<Self>) -> F)
    where
        F: Future<Output = Result<()>> + 'static,
    {
        self.waiting.set_label(text);
        self.pages.set_visible_child_name("wait");
        let work = work(self.clone());
        let this = Rc::downgrade(self);
        let task = Task::spawn(async move {
            if let (Err(e), Some(account)) = (work.await, this.upgrade()) {
                account.show_form(&sentence(&e));
            }
        });
        self.task.replace(Some(task));
    }
}

const IN_BROWSER: &str = "Continue in your browser.\nCandela goes on when you are signed in there.";

/// The error as a sentence.
fn sentence(error: &Error) -> String {
    let text = error.user_message();
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    let mut text = first.unwrap_or_default() + chars.as_str();
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_sentences() {
        assert_eq!(sentence(&Error::NotSignedIn), "Not signed in.");
        let message = "Already one.".to_owned();
        assert_eq!(
            sentence(&Error::InvalidArgument { message }),
            "Already one."
        );
        assert_eq!(CALLBACK, candela_client::PASSKEY_REDIRECT_URI);
    }
}
