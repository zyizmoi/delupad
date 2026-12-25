//! Share a note by a read-only link, from the person's own server.
//!
//! [`Sharing`] is what this device keeps: the server, its links and which of them wait. There is
//! one per app. What needs a note (finding, reading and sending it) is on the window (`send`);
//! the rules of what may go out, and when, are `delu_share`'s.
//!
//! The publish password and the sharing key are kept with the other secrets, and are read only
//! when a request is about to need them. Nothing here runs while nothing changes.

mod beside;
mod page;
mod panel;
mod send;
mod words;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use delu_native::OsRandomSource;
use delu_ports::{Clock, HttpClient, SecretStore as _, SecretValue};
use delu_share::{
    Auth, Book, Client, Fingerprint, LinkId, Listed, Refusal, ServerAddress, SharingKey, Wait,
};
use gpui::{App, AppContext as _, Context, Entity, Global, Task};
use serde::{Deserialize, Serialize};

pub(crate) use panel::SharePanel;

use crate::delu_settings::Secrets;

/// The transport share requests use.
pub(crate) type Http = Arc<dyn HttpClient + Send + Sync>;

/// The one secret item: the publish password and the sharing key.
const SECRET: &str = "delu-share";
/// The book's file in the application data folder.
const BOOK: &str = "share.json";

const NO_KEYCHAIN: &str = "Could not read the keychain. Try again.";

/// The app's clock, as requests are signed with it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AppClock;

impl Clock for AppClock {
    fn now_ms(&self) -> i64 {
        i64::try_from(crate::clock::unix_ms()).unwrap_or(i64::MAX)
    }
}

fn now_ms() -> i64 {
    AppClock.now_ms()
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Stored {
    password: Option<String>,
    key: Option<String>,
}

impl Stored {
    fn key(&self) -> Option<SharingKey> {
        self.key.as_deref().and_then(SharingKey::from_text)
    }
}

/// One link as Settings lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub link: String,
    /// The note's title as readers see it, when this device can open the server's record.
    pub title: Option<String>,
    pub updated_at: Option<i64>,
    pub expires_at: Option<i64>,
}

/// What Settings › Sharing is doing.
#[derive(Default)]
pub(crate) struct SettingsState {
    /// A request of the person's is on its way.
    pub busy: bool,
    pub error: Option<String>,
    /// The links as the server last listed them.
    pub listed: Option<Vec<Row>>,
}

/// What this device keeps about sharing.
pub(crate) struct Sharing {
    pub(crate) book: Book,
    file: PathBuf,
    secrets: Secrets,
    /// The secret item as last read, so the keychain is asked once and not for every frame.
    read: RefCell<Option<Result<Stored, &'static str>>>,
    http: Option<Http>,
    /// Notes (by entry) whose first link is on its way up: one press makes one link, however
    /// often the panel is closed and opened meanwhile.
    pub(crate) making: HashSet<delu_doc::store::EntryKey>,
    /// Links with a send on its way.
    busy: HashSet<String>,
    /// Links to send again once that one ends.
    again: HashSet<String>,
    /// Links with a stop request on its way.
    stopping_now: HashSet<String>,
    timers: HashMap<String, Task<()>>,
    /// The files each link's page was last made from, as they were.
    seen: HashMap<String, Vec<beside::Stamp>>,
    /// How often every link was stopped, sharing reset or the server removed: a link still on
    /// its way up when that happens is stopped as it lands.
    stops: u64,
    /// What the server last refused, by link, and why: not sent again until the note, the links
    /// or the server change.
    refused: HashMap<String, (Fingerprint, Wait)>,
    pub(crate) settings: SettingsState,
}

struct SharingHandle(Entity<Sharing>);

impl Global for SharingHandle {}

/// The app's sharing state, read from disk the first time it is asked for.
pub(crate) fn sharing(cx: &mut App) -> Entity<Sharing> {
    if let Some(handle) = cx.try_global::<SharingHandle>() {
        return handle.0.clone();
    }
    let entity =
        cx.new(|_| Sharing::load(delu_doc::app_dirs::data_dir().join(BOOK), Secrets::open()));
    cx.set_global(SharingHandle(entity.clone()));
    entity
}

impl Sharing {
    fn load(file: PathBuf, secrets: Secrets) -> Self {
        // One that no longer reads is set aside: the next write must not replace the only record
        // here of which links are public.
        let book = crate::settings::read_json_or_set_aside::<Book>(&file).unwrap_or_default();
        Self {
            book,
            file,
            secrets,
            read: RefCell::new(None),
            http: None,
            making: HashSet::new(),
            busy: HashSet::new(),
            again: HashSet::new(),
            stopping_now: HashSet::new(),
            timers: HashMap::new(),
            seen: HashMap::new(),
            stops: 0,
            refused: HashMap::new(),
            settings: SettingsState::default(),
        }
    }

    /// Writes the book and draws what shows it.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let written = serde_json::to_vec(&self.book)
            .map_err(std::io::Error::from)
            .and_then(|bytes| delu_doc::vfs::write_private(&self.file, bytes));
        if let Err(e) = written {
            crate::logging::write(&format!("Could not keep the list of share links: {e}"));
        }
        cx.notify();
        cx.refresh_windows();
    }

    /// Sends requests through `http`: a test's wire to its own server.
    #[cfg(test)]
    pub(crate) fn set_http(&mut self, http: Http) {
        self.http = Some(http);
    }

    /// Keeps secrets in `secrets` from now on: a test's keychain.
    #[cfg(test)]
    pub(crate) fn set_secrets(&mut self, secrets: Secrets) {
        self.secrets = secrets;
        self.read.replace(None);
    }

    /// The server in use.
    pub(crate) fn server(&self) -> Option<ServerAddress> {
        ServerAddress::parse(self.book.server.as_deref()?).ok()
    }

    fn http(&self, server: &ServerAddress) -> Http {
        self.http.clone().unwrap_or_else(|| {
            // Plain http is taken for this computer only (`ServerAddress`).
            crate::delu_egress::share_http(!server.as_str().starts_with("https://"))
        })
    }

    fn stored(&self) -> Result<Stored, &'static str> {
        self.read
            .borrow_mut()
            .get_or_insert_with(|| self.load_secret())
            .clone()
    }

    /// The next use asks the keychain again: after a read that failed, when the person asks.
    pub(crate) fn ask_keychain_again(&self) {
        if matches!(*self.read.borrow(), Some(Err(_))) {
            self.read.replace(None);
        }
    }

    fn load_secret(&self) -> Result<Stored, &'static str> {
        let found = crate::delu_reader::bridge::drive(self.secrets.get(SECRET))
            .and_then(Result::ok)
            .ok_or(NO_KEYCHAIN)?;
        Ok(found
            .and_then(|value| serde_json::from_str(value.expose()).ok())
            .unwrap_or_default())
    }

    fn store(&self, stored: &Stored) -> Result<(), &'static str> {
        let text = serde_json::to_string(stored).map_err(|_| NO_KEYCHAIN)?;
        crate::delu_reader::bridge::drive(self.secrets.set(SECRET, SecretValue::new(text)))
            .and_then(Result::ok)
            .ok_or(NO_KEYCHAIN)?;
        self.read.replace(Some(Ok(stored.clone())));
        Ok(())
    }

    /// The sharing key, made and kept the first time.
    fn key_or_new(&self) -> Result<SharingKey, &'static str> {
        let mut stored = self.stored()?;
        if let Some(key) = stored.key() {
            return Ok(key);
        }
        let key =
            SharingKey::random(&mut OsRandomSource).map_err(|_| "Could not make a sharing key.")?;
        stored.key = Some(key.to_text().to_string());
        self.store(&stored)?;
        Ok(key)
    }

    /// Whether the last read of the keychain failed.
    pub(crate) fn keychain_refused(&self) -> bool {
        matches!(*self.read.borrow(), Some(Err(_)))
    }

    /// Whether the publish password is here: a session-only store forgets it at quit.
    pub(crate) fn has_password(&self) -> bool {
        self.stored().is_ok_and(|stored| stored.password.is_some())
    }

    /// The links Remove server would leave live: the server's list, or those made here.
    pub(crate) fn link_count(&self) -> usize {
        let here = self.book.live().count();
        self.settings
            .listed
            .as_ref()
            .map_or(here, |listed| listed.len().max(here))
    }

    /// Stops that wait for a server no longer in use: only adding it again is sure to do them.
    pub(crate) fn stops_elsewhere(&self) -> usize {
        self.book
            .links
            .iter()
            .filter(|k| k.stopping && k.shared.sent_at.is_some())
            .filter(|k| self.book.server.as_deref() != Some(k.server.as_str()))
            .count()
    }

    /// Stop, on one row of Settings: a link made here is asked for until the server answers; one
    /// made elsewhere is asked for once.
    pub(crate) fn stop_one(&mut self, link: &str, cx: &mut Context<Self>) {
        if self.book.get_mut(link).is_some() {
            return self.stop(&[link.to_owned()], cx);
        }
        let (server, password, _) = match self.owner() {
            Ok(owner) => owner,
            Err(e) => return self.fail(e, cx),
        };
        let Ok(id) = link.parse::<LinkId>() else {
            return;
        };
        self.start(cx);
        let http = self.http(&server);
        let link = link.to_owned();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let client = Client {
                        server: &server,
                        http: &*http,
                        clock: &AppClock,
                    };
                    client
                        .stop(&mut OsRandomSource, Auth::Password(&password), id)
                        .await
                })
                .await;
            let _ = this.update(cx, |s, cx| match result {
                Ok(()) | Err(Refusal::Stopped) => {
                    s.settings.busy = false;
                    s.refused.clear();
                    if let Some(rows) = &mut s.settings.listed {
                        rows.retain(|row| row.link != link);
                    }
                    s.changed(cx);
                }
                Err(refusal) => s.fail(words::refused(&refusal), cx),
            });
        })
        .detach();
    }

    /// The address to hand out for `link`.
    pub(crate) fn url(&self, link: &str) -> Option<String> {
        let kept = self.book.links.iter().find(|k| k.shared.link == link)?;
        let server = ServerAddress::parse(&kept.server).ok()?;
        kept.shared.url(&server, &self.stored().ok()?.key()?).ok()
    }

    /// Stops `links`: readers lose them as soon as the server answers, and it is asked until it
    /// does.
    pub(crate) fn stop(&mut self, links: &[String], cx: &mut Context<Self>) {
        for link in links {
            if let Some(kept) = self.book.get_mut(link) {
                kept.stopping = true;
                kept.wait = None;
            }
            self.timers.remove(link);
            self.again.remove(link);
        }
        self.changed(cx);
        self.retry_stops(cx);
    }

    /// Asks again for every stop the server has not answered.
    pub(crate) fn retry_stops(&mut self, cx: &mut Context<Self>) {
        self.ask_stops(false, cx);
    }

    /// The server just answered, so its waiting stops go now. Stops for another server wait
    /// until the app comes back: nothing says it answers.
    pub(crate) fn retry_stops_here(&mut self, cx: &mut Context<Self>) {
        self.ask_stops(true, cx);
    }

    fn ask_stops(&mut self, here: bool, cx: &mut Context<Self>) {
        let waiting: Vec<(String, String)> = self
            .book
            .links
            .iter()
            .filter(|k| k.stopping && !self.stopping_now.contains(&k.shared.link))
            .filter(|k| !here || self.book.server.as_deref() == Some(k.server.as_str()))
            .map(|k| (k.shared.link.clone(), k.server.clone()))
            .collect();
        // No key is read while nothing waits.
        if waiting.is_empty() {
            return;
        }
        let Ok(stored) = self.stored() else {
            return;
        };
        for (link, server) in waiting {
            let (Ok(address), Ok(id)) = (ServerAddress::parse(&server), link.parse::<LinkId>())
            else {
                continue;
            };
            // The password stops any link of its server; a removed server's needs the key.
            let password = stored
                .password
                .clone()
                .filter(|_| self.book.server.as_deref() == Some(server.as_str()));
            let key = stored.key();
            if password.is_none() && key.is_none() {
                continue;
            }
            self.stopping_now.insert(link.clone());
            let http = self.http(&address);
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move {
                        let client = Client {
                            server: &address,
                            http: &*http,
                            clock: &AppClock,
                        };
                        let auth = match (&password, &key) {
                            (Some(password), _) => Auth::Password(password),
                            (None, Some(key)) => Auth::Key(key),
                            (None, None) => return Err(Refusal::WrongPassword),
                        };
                        client.stop(&mut OsRandomSource, auth, id).await
                    })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    s.stopping_now.remove(&link);
                    if matches!(result, Ok(()) | Err(Refusal::Stopped)) {
                        s.book.forget(&link);
                        s.refused.clear();
                        if let Some(rows) = &mut s.settings.listed {
                            rows.retain(|row| row.link != link);
                        }
                        s.changed(cx);
                    }
                });
            })
            .detach();
        }
    }

    /// What a Settings action needs, or why it cannot start.
    fn owner(&self) -> Result<(ServerAddress, String, Stored), String> {
        let server = self.server().ok_or("No server is set up.")?;
        let stored = self.stored()?;
        let password = stored
            .password
            .clone()
            .ok_or("Type the publish password again.")?;
        Ok((server, password, stored))
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.settings.busy = true;
        self.settings.error = None;
        cx.notify();
        cx.refresh_windows();
    }

    fn fail(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        self.settings.busy = false;
        self.settings.error = Some(error.into());
        cx.notify();
        cx.refresh_windows();
    }

    /// Keeps `typed` as the server once it has taken the password.
    pub(crate) fn set_server(&mut self, typed: &str, password: String, cx: &mut Context<Self>) {
        let address = match ServerAddress::parse(typed) {
            Ok(address) => address,
            Err(bad) => return self.fail(words::bad_address(bad), cx),
        };
        if password.is_empty() {
            return self.fail("Type the publish password.", cx);
        }
        self.start(cx);
        let http = self.http(&address);
        let (server, given) = (address.clone(), password.clone());
        cx.spawn(async move |this, cx| {
            let listed = cx
                .background_spawn(async move {
                    let client = Client {
                        server: &server,
                        http: &*http,
                        clock: &AppClock,
                    };
                    client
                        .list(&mut OsRandomSource, Auth::Password(&given))
                        .await
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let listed = match listed {
                    Ok(listed) => listed,
                    Err(refusal) => return s.fail(words::refused(&refusal), cx),
                };
                let kept = s.stored().and_then(|mut stored| {
                    stored.password = Some(password);
                    s.store(&stored).map(|()| stored)
                });
                match kept {
                    Ok(stored) => {
                        s.book.server = Some(address.as_str().to_owned());
                        s.settings = SettingsState::default();
                        s.adopt(listed, &stored, &HashSet::new(), cx);
                    }
                    Err(e) => s.fail(e, cx),
                }
            });
        })
        .detach();
    }

    /// Asks the server what it keeps, for Settings.
    pub(crate) fn refresh_list(&mut self, cx: &mut Context<Self>) {
        if self.settings.busy || self.book.server.is_none() {
            return;
        }
        let Ok((server, password, _)) = self.owner() else {
            return;
        };
        // Only a link that was here when the question was asked can be found gone.
        let asked: HashSet<String> = self
            .book
            .links
            .iter()
            .map(|k| k.shared.link.clone())
            .collect();
        self.start(cx);
        let http = self.http(&server);
        cx.spawn(async move |this, cx| {
            let listed = cx
                .background_spawn(async move {
                    let client = Client {
                        server: &server,
                        http: &*http,
                        clock: &AppClock,
                    };
                    client
                        .list(&mut OsRandomSource, Auth::Password(&password))
                        .await
                })
                .await;
            let _ = this.update(cx, |s, cx| match (listed, s.stored()) {
                (Ok(listed), Ok(stored)) => {
                    s.settings.busy = false;
                    s.adopt(listed, &stored, &asked, cx);
                }
                (Err(refusal), _) => s.fail(words::refused(&refusal), cx),
                (_, Err(e)) => s.fail(e, cx),
            });
        })
        .detach();
    }

    /// Takes the server's list: its rows for Settings, and links it no longer has are forgotten.
    fn adopt(
        &mut self,
        listed: Vec<Listed>,
        stored: &Stored,
        asked: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        let key = stored.key();
        let server = self.book.server.clone();
        self.book.links.retain(|k| {
            Some(&k.server) != server.as_ref()
                || !asked.contains(&k.shared.link)
                || listed.iter().any(|l| l.id == k.shared.link)
        });
        // The server may have room again, or take what it refused.
        self.refused.clear();
        self.settings.listed = Some(
            listed
                .into_iter()
                .map(|l| Row {
                    title: key.as_ref().and_then(|key| {
                        let link = l.id.parse().ok()?;
                        Some(key.open_record(link, &l.record).ok()?.title)
                    }),
                    link: l.id,
                    updated_at: Some(l.updated_at),
                    expires_at: l.expires_at,
                })
                .collect(),
        );
        self.changed(cx);
        self.retry_stops_here(cx);
    }

    /// Stops every link of the server, here and made elsewhere. The task says whether the server
    /// answered; links made here are asked for again until it does.
    pub(crate) fn stop_all(&mut self, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        self.stops += 1;
        let here: Vec<String> = self.book.live().map(|k| k.shared.link.clone()).collect();
        for link in &here {
            if let Some(kept) = self.book.get_mut(link) {
                kept.stopping = true;
                kept.wait = None;
            }
            self.timers.remove(link);
            self.again.remove(link);
        }
        self.changed(cx);
        let (server, password, _) = match self.owner() {
            Ok(owner) => owner,
            Err(e) => return Task::ready(Err(e)),
        };
        let http = self.http(&server);
        let work = cx.background_spawn(async move {
            let client = Client {
                server: &server,
                http: &*http,
                clock: &AppClock,
            };
            stop_listed(&client, &password).await
        });
        cx.spawn(async move |this, cx| {
            let stopped = work.await;
            this.update(cx, |s, cx| match stopped {
                Ok(()) => {
                    for link in &here {
                        s.book.forget(link);
                    }
                    s.refused.clear();
                    s.settings.listed = Some(Vec::new());
                    s.changed(cx);
                    Ok(())
                }
                Err(refusal) => Err(words::refused(&refusal).to_owned()),
            })
            .unwrap_or_else(|e| Err(e.to_string()))
        })
    }

    /// Stop all, from Settings.
    pub(crate) fn stop_all_pressed(&mut self, cx: &mut Context<Self>) {
        self.start(cx);
        let stopping = self.stop_all(cx);
        cx.spawn(async move |this, cx| {
            let stopped = stopping.await;
            let _ = this.update(cx, |s, cx| match stopped {
                Ok(()) => {
                    s.settings.busy = false;
                    s.changed(cx);
                }
                Err(e) => s.fail(e, cx),
            });
        })
        .detach();
    }

    /// Takes back the stop of `links`, asked a moment ago and not answered: the person chose to
    /// leave them live.
    pub(crate) fn keep_live(&mut self, links: &[String], cx: &mut Context<Self>) {
        for link in links {
            if let Some(kept) = self.book.get_mut(link) {
                kept.stopping = false;
            }
        }
        self.changed(cx);
    }

    /// Forgets the server and its password. The sharing key and the links stay, so adding the
    /// same server again brings them back.
    pub(crate) fn remove_server(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut stored) = self.stored() {
            stored.password = None;
            if let Err(e) = self.store(&stored) {
                return self.fail(e, cx);
            }
        }
        self.book.server = None;
        self.stops += 1;
        self.timers.clear();
        self.settings = SettingsState::default();
        self.changed(cx);
    }

    /// Stops every link and makes a new sharing key, the only one the server then takes.
    pub(crate) fn reset(&mut self, cx: &mut Context<Self>) {
        let (server, password, _) = match self.owner() {
            Ok(owner) => owner,
            Err(e) => return self.fail(e, cx),
        };
        let Ok(key) = SharingKey::random(&mut OsRandomSource) else {
            return self.fail("Could not make a sharing key.", cx);
        };
        self.stops += 1;
        let here: Vec<String> = self
            .book
            .links
            .iter()
            .filter(|k| Some(&k.server) == self.book.server.as_ref())
            .map(|k| k.shared.link.clone())
            .collect();
        self.start(cx);
        let http = self.http(&server);
        let new = key.clone();
        let work = cx.background_spawn(async move {
            let client = Client {
                server: &server,
                http: &*http,
                clock: &AppClock,
            };
            stop_listed(&client, &password).await?;
            client.add_key(&password, &new.public(), true).await
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |s, cx| {
                if let Err(refusal) = done {
                    return s.fail(words::refused(&refusal), cx);
                }
                let kept = s.stored().and_then(|mut stored| {
                    stored.key = Some(key.to_text().to_string());
                    s.store(&stored)
                });
                if let Err(e) = kept {
                    return s.fail(e, cx);
                }
                // Not one that landed meanwhile: its own stop may still be on its way.
                for link in &here {
                    s.book.forget(link);
                }
                s.timers.clear();
                s.refused.clear();
                s.settings = SettingsState {
                    listed: Some(Vec::new()),
                    ..SettingsState::default()
                };
                s.changed(cx);
            });
        })
        .detach();
    }
}

/// Stops every link the server lists.
async fn stop_listed(
    client: &Client<'_, dyn HttpClient + Send + Sync, AppClock>,
    password: &str,
) -> Result<(), Refusal> {
    let auth = Auth::Password(password);
    for listed in client.list(&mut OsRandomSource, auth).await? {
        let Ok(link) = listed.id.parse() else {
            continue;
        };
        match client.stop(&mut OsRandomSource, auth, link).await {
            Ok(()) | Err(Refusal::Stopped) => {}
            Err(refusal) => return Err(refusal),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_list_of_links_is_set_aside_not_overwritten() {
        let file = delu_doc::app_dirs::data_dir().join(BOOK);
        delu_doc::vfs::create_dir_all(file.parent().expect("a folder")).expect("made");
        let torn = br#"{"server":"https://example.org","links":[{"id":"#;
        delu_doc::vfs::write(&file, torn).expect("written");
        let sharing = Sharing::load(file.clone(), Secrets::memory());
        assert_eq!(sharing.book, Book::default());
        let aside = file.with_file_name(format!("{BOOK}.bad"));
        assert_eq!(delu_doc::vfs::read(&aside).expect("kept"), torn);
        assert!(
            delu_doc::vfs::read(&file).is_err(),
            "nothing left to write over"
        );
    }
}
