//! Delu Sync QA preview for the web quick build (feature `debug-api` only,
//! never in release): `__delu.dsyncOpen(name)` shows one native Delu Sync
//! screen (mockup sections 1-9) over the demo library, driven by real
//! ceremonies against the in-memory server (`delu-sync-server` core behind a
//! fake HTTP port) so QR payloads, codes and fingerprints are genuine.
//! Buttons close the preview; this is a pixel-check surface, not a client.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

use delu_crypt::{PairContext, VaultId, device_fingerprint, generate_manual_code};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, MemorySecretStore, PortError,
    PortFuture, RandomSource, SequenceRandomSource,
};
use delu_sync::client::{Client, ClientConfig, DeviceIdentity};
use delu_sync_server::{CreationGate, Limits, MemoryStore, ServerConfig, handle};
use gpui::*;

use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize};

const ORIGIN: &str = "https://sync.example";
const NOW: i64 = 1_700_000_000_000;
const HOST: &str = "delu-sync.example.workers.dev";

thread_local! {
    static PREVIEW: Cell<Option<&'static str>> = const { Cell::new(None) };
    static DATA: RefCell<Option<QaData>> = const { RefCell::new(None) };
    static ENSURING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn is_open() -> bool {
    PREVIEW.with(|p| p.get().is_some())
}

fn close() {
    PREVIEW.with(|p| p.set(None));
}

#[derive(Clone)]
struct QaData {
    vault_id: String,
    pairing_id: String,
    code_display: String,
    recovery_key: String,
    own_name: String,
    own_fp: String,
    other_name: String,
    other_fp: String,
    third_name: String,
    third_fp: String,
}

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        NOW
    }
}

struct XorShift(u64);

impl RandomSource for XorShift {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PortError> {
        for slot in dest.iter_mut() {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            *slot = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8;
        }
        Ok(())
    }
}

struct FakeServer {
    store: MemoryStore,
    config: ServerConfig,
    rng: SequenceRandomSource,
}

#[derive(Clone)]
struct FakeHttp {
    server: Arc<Mutex<FakeServer>>,
}

impl HttpClient for FakeHttp {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let server = self.server.clone();
        Box::pin(async move {
            let path = request
                .url
                .strip_prefix(ORIGIN)
                .unwrap_or(&request.url)
                .to_string();
            let method = match request.method {
                HttpMethod::Get => "GET",
                HttpMethod::Post => "POST",
                HttpMethod::Put => "PUT",
                HttpMethod::Delete => "DELETE",
                _ => "PATCH",
            }
            .to_string();
            let mut guard = server.lock().unwrap();
            let FakeServer { store, config, rng } = &mut *guard;
            let response = handle(
                store,
                config,
                delu_sync_server::Request {
                    method,
                    path,
                    headers: request.headers,
                    body: request.body,
                },
                NOW,
                rng,
            );
            Ok(HttpResponse {
                status: response.status,
                headers: response.headers,
                body: response.body,
            })
        })
    }
}

fn fingerprint_display(bytes: &[u8; 16]) -> String {
    let text = VaultId::from_bytes(*bytes).to_string();
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Runs the real ceremonies once (create, pair B, approve) and keeps the
/// display data they produce. Spawned on first open; screens show a loading
/// dialog until it lands.
fn ensure_data(cx: &mut Context<Workspace>) {
    if DATA.with(|d| d.borrow().is_some()) || ENSURING.with(|e| e.get()) {
        return;
    }
    ENSURING.with(|e| e.set(true));
    cx.spawn(async move |this, cx| {
        let http = FakeHttp {
            server: Arc::new(Mutex::new(FakeServer {
                store: MemoryStore::new(),
                config: ServerConfig {
                    origin: ORIGIN.into(),
                    creation_gate: CreationGate::Open,
                    limits: Limits::default(),
                    challenge_secret: [7u8; 32],
                },
                rng: SequenceRandomSource::new((0u8..=255).cycle().take(16384).collect()),
            })),
        };
        let clock = FixedClock;
        let secrets_a = MemorySecretStore::new();
        let secrets_b = MemorySecretStore::new();
        let mut rng_a = XorShift(11);
        let mut rng_b = XorShift(22);
        let cfg = |name: &str| ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: name.into(),
            creation_secret: None,
        };
        let mut prepared = {
            let mut client =
                Client::try_new(&http, &secrets_a, &clock, cfg("Studio Mac"), &mut rng_a)
                    .expect("qa client");
            futures::executor::block_on(client.prepare_vault()).expect("qa prepare")
        };
        let vault_id = prepared.session.vault_id;
        let recovery_key = prepared.recovery_key.to_string();
        {
            let mut client =
                Client::try_new(&http, &secrets_a, &clock, cfg("Studio Mac"), &mut rng_a)
                    .expect("qa client");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("qa commit");
        }
        let session_a = prepared.session;
        let head = session_a.head_manifest_id.expect("qa head");
        let own_fp = fingerprint_display(&device_fingerprint(&session_a.identity.ed_pub()));
        let invite = {
            let mut client =
                Client::try_new(&http, &secrets_a, &clock, cfg("Studio Mac"), &mut rng_a)
                    .expect("qa client");
            futures::executor::block_on(client.open_pairing(&session_a)).expect("qa open pairing")
        };
        let pairing_id = invite.pairing_id.to_string();
        let code = generate_manual_code(&mut rng_a).expect("qa code");
        let cut = 4.min(code.len());
        let code_display = format!("{} {}", &code[..cut], &code[cut..]);
        let ctx = PairContext {
            vault_id,
            pairing_id: invite.pairing_id,
        };
        let approver = {
            let mut client =
                Client::try_new(&http, &secrets_a, &clock, cfg("Studio Mac"), &mut rng_a)
                    .expect("qa client");
            let (_hello, approver) = futures::executor::block_on(client.start_manual_approver(
                &session_a,
                invite.pairing_id,
                head,
                &code,
            ))
            .expect("qa hello");
            approver
        };
        let identity_b = futures::executor::block_on(DeviceIdentity::load_or_create(
            &secrets_b, &mut rng_b, vault_id,
        ))
        .expect("qa identity b");
        let progress_b = {
            let mut client = Client::try_new(&http, &secrets_b, &clock, cfg("Pixel 9"), &mut rng_b)
                .expect("qa client");
            futures::executor::block_on(client.join_manual(
                vault_id,
                invite.pairing_id,
                &code,
                &identity_b,
                "Pixel 9",
            ))
            .expect("qa join")
        };
        let payload = {
            let mut client =
                Client::try_new(&http, &secrets_a, &clock, cfg("Studio Mac"), &mut rng_a)
                    .expect("qa client");
            let msg_a = futures::executor::block_on(client.poll_manual_msg_a(&session_a, ctx))
                .expect("qa msg a");
            let key = approver.finish(&msg_a).expect("qa pake");
            let payload =
                futures::executor::block_on(client.poll_manual_join(&session_a, ctx, &key))
                    .expect("qa poll join");
            let mut session_a = session_a;
            futures::executor::block_on(client.approve_manual(
                &mut session_a,
                ctx,
                &key,
                &payload,
                head,
            ))
            .expect("qa approve");
            payload
        };
        {
            let mut client = Client::try_new(&http, &secrets_b, &clock, cfg("Pixel 9"), &mut rng_b)
                .expect("qa client");
            let _session_b =
                futures::executor::block_on(client.collect_manual(&progress_b, &identity_b))
                    .expect("qa collect");
        }
        let third = DeviceIdentity::generate(&mut rng_b).expect("qa third");
        let data = QaData {
            vault_id: vault_id.to_string(),
            pairing_id,
            code_display,
            recovery_key,
            own_name: "Studio Mac".into(),
            own_fp,
            other_name: if payload.device_name.is_empty() {
                "Pixel 9".into()
            } else {
                payload.device_name.clone()
            },
            other_fp: fingerprint_display(&device_fingerprint(&payload.ed_public)),
            third_name: "ThinkPad X1".into(),
            third_fp: fingerprint_display(&device_fingerprint(&third.ed_pub())),
        };
        DATA.with(|d| *d.borrow_mut() = Some(data));
        ENSURING.with(|e| e.set(false));
        let _ = this.update(cx, |_w, cx| cx.notify());
    })
    .detach();
}

/// `__delu.dsyncOpen(name)`: shows one mockup screen (sections 1-9).
pub(crate) fn open(_ws: &mut Workspace, name: &str, cx: &mut Context<Workspace>) -> bool {
    let screen: &'static str = match name {
        "consent" => "consent",
        "recovery" => "recovery",
        "gated" => "gated",
        "add" => "add",
        "approve" => "approve",
        "join" => "join",
        "join-waiting" => "join-waiting",
        "join-done" => "join-done",
        "recover" => "recover",
        "recover-working" => "recover-working",
        "recover-done" => "recover-done",
        "remove" => "remove",
        "delete" => "delete",
        "off" => "off",
        "on" => "on",
        "on-advanced" => "on-advanced",
        "git-warning" => "git-warning",
        "removed" => "removed",
        "close" => {
            close();
            cx.notify();
            return true;
        }
        _ => return false,
    };
    PREVIEW.with(|p| p.set(Some(screen)));
    ensure_data(cx);
    cx.notify();
    true
}

fn ink(s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(delu::color(Token::Ink))
        .child(s.into())
}

fn dim(s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(px(17.))
        .text_color(delu::color(Token::Ink3))
        .child(s.into())
}

fn mono(s: impl Into<SharedString>) -> Div {
    div()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(13.))
        .text_color(delu::color(Token::Ink))
        .child(s.into())
}

fn tinted_box(child: AnyElement) -> AnyElement {
    div()
        .w_full()
        .rounded(px(10.))
        .bg(crate::design::color::secondary())
        .border_1()
        .border_color(delu::color(Token::Ink3))
        .px(px(16.))
        .py(px(14.))
        .child(child)
        .into_any_element()
}

fn code_display(text: &str) -> AnyElement {
    tinted_box(
        div()
            .w_full()
            .text_center()
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(20.))
            .text_color(delu::color(Token::Ink))
            .child(text.to_owned())
            .into_any_element(),
    )
}

fn fp_box(text: &str) -> AnyElement {
    tinted_box(
        div()
            .w_full()
            .text_center()
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(13.))
            .text_color(delu::color(Token::Ink))
            .child(text.to_owned())
            .into_any_element(),
    )
}

fn mono_small(s: impl Into<SharedString>) -> Div {
    div()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(delu::color(Token::Ink3))
        .child(s.into())
}

fn callout(lines: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(px(10.))
        .rounded(px(10.))
        .bg(crate::design::color::secondary())
        .border_1()
        .border_color(delu::color(Token::Ink3))
        .px(px(14.))
        .py(px(12.))
        .child(crate::design::icon("info", 16., delu::color(Token::Ink3)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(lines),
        )
        .into_any_element()
}

fn mock_field(text: &str, w: f32) -> AnyElement {
    div()
        .w(px(w))
        .h(px(28.))
        .rounded(px(6.))
        .border_1()
        .border_color(delu::color(Token::Rule))
        .px(px(8.))
        .flex()
        .items_center()
        .child(
            div()
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(12.5))
                .text_color(delu::color(Token::Ink))
                .child(text.to_owned()),
        )
        .into_any_element()
}

fn close_btn(cx: &mut Context<Workspace>, id: &'static str, label: &'static str) -> AnyElement {
    Button::ghost(id)
        .sized(ButtonSize::Sm)
        .label(label)
        .on_click(cx.listener(|_w, _, _, cx| {
            close();
            cx.notify();
        }))
        .into_any_element()
}

fn close_btn_icon(
    cx: &mut Context<Workspace>,
    id: &'static str,
    label: &'static str,
    icon: &'static str,
) -> AnyElement {
    Button::ghost(id)
        .sized(ButtonSize::Sm)
        .icon(icon)
        .label(label)
        .on_click(cx.listener(|_w, _, _, cx| {
            close();
            cx.notify();
        }))
        .into_any_element()
}

/// Per-row button with a unique id (L4: device rows must not share one).
fn close_btn_id(cx: &mut Context<Workspace>, id: String, label: &'static str) -> AnyElement {
    Button::ghost(id)
        .sized(ButtonSize::Sm)
        .label(label)
        .on_click(cx.listener(|_w, _, _, cx| {
            close();
            cx.notify();
        }))
        .into_any_element()
}

fn primary_btn(cx: &mut Context<Workspace>, id: &'static str, label: String) -> AnyElement {
    Button::primary(id)
        .sized(ButtonSize::Sm)
        .label(label)
        .on_click(cx.listener(|_w, _, _, cx| {
            close();
            cx.notify();
        }))
        .into_any_element()
}

struct Spec {
    title: String,
    description: Option<String>,
    width: f32,
    alert: bool,
    body: Vec<AnyElement>,
    footer: AnyElement,
}

fn spec_for(screen: &str, d: &QaData, cx: &mut Context<Workspace>) -> Spec {
    match screen {
        "consent" => Spec {
            title: "Delu Sync".into(),
            description: Some(HOST.into()),
            width: 480.,
            alert: false,
            body: vec![
                ink(format!("Delu Sync keeps an encrypted copy of this library on {HOST}. Your notes are encrypted on this device first. The server gets scrambled blobs with random names \u{2014} never your file names or your words. It can see blob sizes, times, and how many changes you make.")).into_any_element(),
                ink("Delu Sync creates a recovery key for this library and shows it once. Keep it somewhere safe: if you lose every device and the recovery key, the cloud copy can't be opened again. Your files on this device are not affected.").into_any_element(),
                dim(format!("{HOST} is our hosted server. There is no account and no email. Nothing is uploaded until you turn this on. To use your own server instead, type its address under Advanced in Settings.")).into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-not-now", "Not now"))
                .child(primary_btn(cx, "qa-consent-yes", "Turn on Delu Sync".into()))
                .into_any_element(),
        },
        "recovery" => Spec {
            title: "Keep this recovery key".into(),
            description: Some(format!("Delu Sync is on for this library on {HOST} \u{2014} our hosted server. This key is shown once \u{2014} Delu does not keep a copy.")),
            width: 480.,
            alert: false,
            body: vec![
                tinted_box(
                    div()
                        .w_full()
                        .text_center()
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(14.))
                        .text_color(delu::color(Token::Ink))
                        .child(d.recovery_key.clone())
                        .into_any_element(),
                ),
                div().w_full().text_center().child(dim("Written as it prints")).into_any_element(),
                div().flex().gap(px(8.)).flex_wrap()
                    .child(close_btn_icon(cx, "qa-key-print", "Print", "printer"))
                    .child(close_btn_icon(cx, "qa-key-save", "Save as file\u{2026}", "download"))
                    .into_any_element(),
                callout(vec![
                    ink("If you lose every device and this key, the synced copy can't be opened again.").into_any_element(),
                    dim("Your files on this device are not affected.").into_any_element(),
                ]),
                div().flex().items_center().gap(px(8.))
                    .child(crate::settings::switch("qa-kept", true))
                    .child(ink("I kept this recovery key somewhere safe"))
                    .into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-rec-not-now", "Not now"))
                .child(primary_btn(cx, "qa-rec-finish", "Finish".into()))
                .into_any_element(),
        },
        "gated" => Spec {
            title: "Sync isn't open yet".into(),
            description: None,
            width: 480.,
            alert: false,
            body: vec![
                ink(format!("Our hosted server, {HOST}, opens to everyone when the hosted beta starts. Until then, creating a vault there needs a creation secret from us.")).into_any_element(),
                ink("You can still turn on Delu Sync with your own server under Advanced in Settings, or use git sync instead. Your files on this device are unchanged.").into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-gated-not-now", "Not now"))
                .child(close_btn(cx, "qa-gated-git", "Use git sync"))
                .child(close_btn(cx, "qa-gated-own", "Use your own server"))
                .into_any_element(),
        },
        "add" => Spec {
            title: "Add a device".into(),
            description: Some("Type this code on the new device, with the vault id and pairing id below.".into()),
            width: 480.,
            alert: false,
            body: vec![
                code_display(&d.code_display),
                mono_small("Expires in 9:41 \u{b7} after 10 minutes, make a new code").into_any_element(),
                mono_small(format!("Vault ID {}", d.vault_id)).into_any_element(),
                mono_small(format!("Pairing ID {}", d.pairing_id)).into_any_element(),
                ink("Waiting for a device \u{2014} the new device connects on its own. When it does, its name and fingerprint appear here for approval.").into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).child(close_btn(cx, "qa-add-cancel", "Cancel")).into_any_element(),
        },
        "approve" => Spec {
            title: format!("{} wants to join", d.other_name),
            description: Some(format!("{HOST} \u{b7} this library")),
            width: 480.,
            alert: false,
            body: vec![
                dim("Fingerprint on the new device \u{2014} check it matches its screen").into_any_element(),
                fp_box(&d.other_fp),
                ink("Approve only if the new device shows the same fingerprint.").into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-approve-not-now", "Not now"))
                .child(primary_btn(cx, "qa-approve-go", format!("Approve {}", d.other_name)))
                .into_any_element(),
        },
        "join" => Spec {
            title: "Join a Delu Sync library".into(),
            description: Some("Type the code from a device that is already in.".into()),
            width: 480.,
            alert: false,
            body: vec![
                dim("Delu Sync server \u{b7} prefilled \u{2014} ours, or yours from Advanced").into_any_element(),
                mock_field(&format!("https://{HOST}"), 420.),
                dim("Vault ID \u{b7} from the other device's screen").into_any_element(),
                mock_field(&d.vault_id, 420.),
                dim("Pairing ID \u{b7} from the other device's screen").into_any_element(),
                mock_field(&d.pairing_id, 420.),
                dim("Pairing code \u{b7} 8 digits").into_any_element(),
                mock_field(&d.code_display, 420.),
                dim("This device's name").into_any_element(),
                mock_field(&d.other_name, 420.),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-join-cancel", "Cancel"))
                .child(primary_btn(cx, "qa-join-go", "Join".into()))
                .into_any_element(),
        },
        "join-waiting" => Spec {
            title: "Waiting for approval".into(),
            description: None,
            width: 448.,
            alert: false,
            body: vec![
                ink("The other device hasn't approved this device yet. Keep this screen open.").into_any_element(),
                dim("This device's fingerprint \u{2014} the other device will show it to check").into_any_element(),
                fp_box(&d.other_fp),
            ],
            footer: div().flex().items_center().gap(px(8.)).child(close_btn(cx, "qa-join-cancel2", "Cancel")).into_any_element(),
        },
        "join-done" => Spec {
            title: format!("{} is in", d.other_name),
            description: None,
            width: 448.,
            alert: false,
            body: vec![
                ink(format!("This device now syncs with {HOST}. Notes already here stay; the first sync merges them with the synced copy.")).into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).child(primary_btn(cx, "qa-join-open-lib", "Open library".into())).into_any_element(),
        },
        "recover" => Spec {
            title: "Recover on this device".into(),
            description: Some("Use the recovery key from when Delu Sync was turned on.".into()),
            width: 480.,
            alert: false,
            body: vec![
                dim("Delu Sync server \u{b7} prefilled \u{2014} ours, or yours from Advanced").into_any_element(),
                mock_field(&format!("https://{HOST}"), 420.),
                dim("Vault ID").into_any_element(),
                mock_field(&d.vault_id, 420.),
                dim("Recovery key").into_any_element(),
                mock_field("", 420.),
                dim("Paste or type it with or without dashes. The key stays on this device and is not stored after recovery.").into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-rec-cancel", "Cancel"))
                .child(primary_btn(cx, "qa-rec-go", "Recover".into()))
                .into_any_element(),
        },
        "recover-working" => Spec {
            title: "Recover on this device".into(),
            description: None,
            width: 448.,
            alert: false,
            body: vec![
                ink("Opening the synced copy\u{2026}").into_any_element(),
                dim("\u{2713} Recovery key checked on this device").into_any_element(),
                dim(format!("Downloading encrypted notes from {HOST} \u{b7} First sync")).into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).child(close_btn(cx, "qa-rec-cancel2", "Cancel")).into_any_element(),
        },
        "recover-done" => Spec {
            title: "Library recovered".into(),
            description: None,
            width: 448.,
            alert: false,
            body: vec![
                ink(format!("This device is in Devices, and syncs with {HOST}. Keep the recovery key where it is \u{2014} it is still the only way back in if every device is lost.")).into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).child(primary_btn(cx, "qa-rec-open-lib", "Open library".into())).into_any_element(),
        },
        "remove" => Spec {
            title: format!("Remove {}?", d.other_name),
            description: None,
            width: 448.,
            alert: true,
            body: vec![
                ink(format!("{} can no longer sync, starting now. It keeps whatever it already downloaded \u{2014} removing it can't reach into a device you don't have, and it can still read copies it already has. It cannot re-join by recovery: that needs your recovery key, which devices never store. Keep that key like a vault key.", d.other_name)).into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-remove-cancel", "Cancel"))
                .child(Button::destructive("qa-remove-confirm").sized(ButtonSize::Sm).label("Remove device").on_click(cx.listener(|_w, _, _, cx| { close(); cx.notify(); })))
                .into_any_element(),
        },
        "delete" => Spec {
            title: "Delete vault on server?".into(),
            description: None,
            width: 448.,
            alert: true,
            body: vec![
                ink(format!("This permanently deletes the encrypted copy on {HOST}: every blob, the change list, and the device keys. The server purges it within 7 days; you can cancel any time before the purge. After that it cannot be undone or recovered \u{2014} by us either. Files on this device are not deleted.")).into_any_element(),
                dim("Type DELETE to begin").into_any_element(),
                mock_field("", 220.),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-delete-cancel", "Cancel"))
                .child(Button::destructive("qa-delete-confirm").sized(ButtonSize::Sm).label("Delete vault").disabled(true))
                .into_any_element(),
        },
        "removed" => Spec {
            title: "This device was removed".into(),
            description: None,
            width: 480.,
            alert: false,
            body: vec![
                ink(format!("{} removed this device from Delu Sync. It can no longer sync with {HOST}.", d.own_name)).into_any_element(),
                dim("Files already on this device are unchanged, and this device can still read them. To sync again, pair this device from a device that is still in, or recover with the recovery key.").into_any_element(),
            ],
            footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                .child(close_btn(cx, "qa-removed-off", "Turn Delu Sync off on this device"))
                .child(close_btn(cx, "qa-removed-settings", "Open Settings"))
                .into_any_element(),
        },
        _ => group_spec(screen, d, cx),
    }
}

fn group_rows(screen: &str, d: &QaData, cx: &mut Context<Workspace>) -> Vec<AnyElement> {
    let mut rows: Vec<AnyElement> = Vec::new();
    let row = |title: &'static str, desc: String, control: AnyElement| {
        crate::settings::row_named(title, Some(desc.into()), control, "sync-row-title")
            .into_any_element()
    };
    let on = screen != "off";
    rows.push(row(
        "Delu Sync",
        if on {
            format!("On: encrypted copy on {HOST}, our hosted server.")
        } else {
            "Off: nothing is uploaded. On: notes are encrypted on this device first, and the encrypted copy is kept on the server below.".into()
        },
        div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child(if on { "On" } else { "Off" }).into_any_element(),
    ));
    rows.push(row(
        "Delu Sync server",
        if on { "Our hosted server receives encrypted blobs with random names, sizes and times \u{2014} never file names or words. Your own server sits under Advanced.".into() } else { "Ours, filled in for you. Nothing is sent until you turn Delu Sync on.".into() },
        mock_field(&format!("https://{HOST}"), 240.),
    ));
    rows.push(row(
        "This device's name",
        "One name for git sync and Delu Sync. Your other devices see it when you add this device."
            .into(),
        mock_field(&d.own_name, 160.),
    ));
    if on {
        rows.push(row(
            "Sync now",
            "Synced 3 min ago to delu-sync.example.workers.dev.".into(),
            close_btn(cx, "qa-sync-now", "Sync now"),
        ));
        if screen == "git-warning" {
            rows.push(row(
                "Git sync is also on",
                "Sync with a remote and Delu Sync would both write to this library. Two syncs writing one folder can hurt notes, so one should pause here.".into(),
                div().flex().flex_col().gap(px(6.)).items_end()
                    .child(close_btn(cx, "qa-git-keep", "Keep both on"))
                    .child(close_btn(cx, "qa-git-pause", "Pause Delu Sync here")).into_any_element(),
            ));
        }
        rows.push(row(
            "Devices",
            "Devices enrolled in this library's encrypted copy.".into(),
            div().into_any_element(),
        ));
        for (name, fp, own) in [
            (&d.own_name, &d.own_fp, true),
            (&d.other_name, &d.other_fp, false),
            (&d.third_name, &d.third_fp, false),
        ] {
            let label = if own {
                format!("{name} \u{b7} This device")
            } else {
                name.clone()
            };
            let control: AnyElement = if own {
                div()
                    .text_size(px(12.5))
                    .text_color(delu::color(Token::Ink3))
                    .child("This device")
                    .into_any_element()
            } else {
                close_btn_id(cx, format!("qa-remove-{fp}"), "Remove\u{2026}")
            };
            rows.push(
                crate::settings::row_named(
                    label,
                    Some(fp.clone().into()),
                    control,
                    "sync-row-title",
                )
                .into_any_element(),
            );
        }
        rows.push(row(
            "Add a device",
            "Pair another device with an 8-digit code.".into(),
            close_btn(cx, "qa-add-row", "Add a device"),
        ));
        rows.push(row(
            "Turn off",
            "Leaves the copy on the server; only Delete vault on server\u{2026} removes it.".into(),
            close_btn(cx, "qa-turn-off", "Turn off"),
        ));
        rows.push(row("Delete vault on server\u{2026}", "Your server, your limits. This deletes the encrypted copy on the server (purge within 7 days). Files on this device are not deleted.".into(), close_btn(cx, "qa-delete-row", "Delete vault on server\u{2026}")));
    } else {
        rows.push(row(
            "Add this device\u{2026}",
            "Join a library that is already on Delu Sync, by typed code.".into(),
            close_btn(cx, "qa-join-row", "Add this device\u{2026}"),
        ));
        rows.push(row(
            "Recover\u{2026}",
            "No enrolled device left: open the synced copy with the recovery key.".into(),
            close_btn(cx, "qa-recover-row", "Recover\u{2026}"),
        ));
        rows.push(row(
            "Turn on Delu Sync",
            format!("Nothing is uploaded until you turn this on. {HOST} is our hosted server."),
            primary_btn(cx, "qa-turn-on-row", "Turn on Delu Sync".into()),
        ));
    }
    rows.push(row(
        "Advanced",
        "Your own server, and the creation secret our server asks for until the hosted beta opens."
            .into(),
        div()
            .text_size(px(12.5))
            .text_color(delu::color(Token::Ink3))
            .child(if screen == "on-advanced" {
                "Hide"
            } else {
                "Show"
            })
            .into_any_element(),
    ));
    if screen == "on-advanced" {
        rows.push(row(
            "Use your own server",
            format!("Type your own server's https address to use it instead of ours. Leave empty to use our hosted server, {HOST}."),
            mock_field("https://sync.example.com", 240.),
        ));
        rows.push(row(
            "Creation secret",
            format!("For our server until the hosted beta opens, and for gated servers of your own. Kept in your keychain for {HOST}; sent only when a vault is created there. Without it on our server, creation shows \u{201c}Sync isn't open yet\u{201d}."),
            div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022} saved").into_any_element(),
        ));
    }
    rows
}

fn group_spec(screen: &str, d: &QaData, cx: &mut Context<Workspace>) -> Spec {
    let mut body = group_rows(screen, d, cx);
    if screen != "off" {
        body.push(dim(format!(
            "On our hosted server, {HOST}: encrypted note blobs and a change list (random ids, sizes, times), this library's device public keys, and the recovery slot (scrambled, useless without your recovery key). Not stored: file names, note text, your email \u{2014} there is no account."
        )).into_any_element());
    }
    Spec {
        title: "Delu Sync".into(),
        description: None,
        width: 640.,
        alert: false,
        body,
        footer: div().into_any_element(),
    }
}

/// The preview overlay: the same Dialog/bottom-sheet split as native.
pub(crate) fn overlay(
    _ws: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let screen = PREVIEW.with(|p| p.get())?;
    let data = DATA.with(|d| d.borrow().clone());
    let spec = match &data {
        Some(d) => spec_for(screen, d, cx),
        None => Spec {
            title: "Delu Sync".into(),
            description: Some("Preparing the preview from a real in-memory pairing\u{2026}".into()),
            width: 448.,
            alert: false,
            body: vec![
                dim("Creating a vault and pairing two devices in the in-memory server\u{2026}")
                    .into_any_element(),
            ],
            footer: div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(close_btn(cx, "qa-loading-close", "Close"))
                .into_any_element(),
        },
    };
    let compact =
        f32::from(window.viewport_size().width) < crate::delu_mobile::size_class::PHONE_MAX;
    if compact {
        return Some(compact_sheet(spec, window, cx));
    }
    if matches!(screen, "off" | "on" | "on-advanced" | "git-warning") {
        // Group screens mirror the Settings page itself (mockup sections 1, 4
        // and 8), not a dialog: a plain panel with the section caption and the
        // rows, no title bar, no Close footer.
        let vh = f32::from(window.viewport_size().height);
        let panel = div()
            .w(px(640.))
            .max_h(px((vh - 80.).max(300.)))
            .rounded(px(12.))
            .bg(crate::design::color::popover())
            .border_1()
            .border_color(crate::design::color::border())
            .shadow(crate::design::shadow::dialog())
            .px(px(24.))
            .py(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(16.))
                    .font_weight(FontWeight(650.))
                    .text_color(delu::color(Token::Ink3))
                    .child("Delu Sync"),
            )
            .child(
                div()
                    .id("delu-sync-qa-panel-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(spec.body),
            );
        return Some(
            deferred(
                crate::design::scrim()
                    .id("delu-sync-qa-scrim")
                    .debug_selector(|| "delu-sync-qa-scrim".into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_w, _, _, cx| {
                            close();
                            cx.notify();
                        }),
                    )
                    .child(panel),
            )
            .with_priority(3)
            .into_any_element(),
        );
    }
    let mut dialog = if spec.alert {
        crate::design::Dialog::alert("delu-sync-qa-dialog")
    } else {
        crate::design::Dialog::new("delu-sync-qa-dialog")
    }
    .w(px(spec.width))
    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    .title(spec.title.clone());
    if let Some(description) = &spec.description {
        dialog = dialog.description(description.clone());
    }
    for el in spec.body {
        dialog = dialog.child(el);
    }
    let dialog = dialog.footer(spec.footer);
    Some(
        deferred(
            crate::design::scrim()
                .id("delu-sync-qa-scrim")
                .debug_selector(|| "delu-sync-qa-scrim".into())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_w, _, _, cx| {
                        close();
                        cx.notify();
                    }),
                )
                .child(dialog),
        )
        .with_priority(3)
        .into_any_element(),
    )
}

fn compact_sheet(spec: Spec, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let vh = f32::from(window.viewport_size().height);
    let vw = f32::from(window.viewport_size().width);
    let safe_b = crate::delu_mobile::env(cx).safe.bottom;
    let mut body_col = div()
        .id("delu-sync-qa-sheet-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(20.))
        .py(px(8.))
        .flex()
        .flex_col()
        .gap(px(10.));
    if let Some(description) = &spec.description {
        body_col = body_col.child(dim(description.clone()));
    }
    for el in spec.body {
        body_col = body_col.child(el);
    }
    let inner = div()
        .id("delu-sync-qa-sheet")
        .debug_selector(|| "delu-sync-qa-sheet".into())
        .relative()
        .w(px(vw))
        .h(px(vh * 0.85))
        .flex()
        .flex_col()
        .bg(crate::design::color::popover())
        .border_t_1()
        .border_color(crate::design::color::border())
        .rounded_t(px(crate::delu_mobile::sheet::RADIUS))
        .shadow(crate::design::shadow::popover())
        .overflow_hidden()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w(px(36.))
                .h(px(5.))
                .rounded(px(3.))
                .bg(crate::design::color::border())
                .mx_auto()
                .mt(px(8.))
                .mb(px(2.)),
        )
        .child(
            div()
                .flex_none()
                .h(px(48.))
                .px(px(24.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(20.))
                        .child(spec.title.clone()),
                )
                .child(
                    Button::ghost("delu-sync-qa-close")
                        .debug_selector(|| "delu-sync-qa-close".into())
                        .sized(ButtonSize::Sm)
                        .icon("x")
                        .on_click(cx.listener(|_w, _, _, cx| {
                            close();
                            cx.notify();
                        })),
                ),
        )
        .child(body_col)
        .child(
            div()
                .flex_none()
                .px(px(20.))
                .pb(px(safe_b + 12.))
                .child(spec.footer),
        );
    let scrim = div()
        .id("delu-sync-qa-scrim")
        .debug_selector(|| "delu-sync-qa-scrim".into())
        .absolute()
        .inset_0()
        .occlude()
        .bg(crate::design::color::overlay())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_w, _, _, cx| {
                close();
                cx.notify();
            }),
        );
    div()
        .absolute()
        .inset_0()
        .child(scrim)
        .child(
            deferred(
                anchored()
                    .position(point(px(0.), px(vh)))
                    .anchor(Anchor::BottomLeft)
                    .child(inner),
            )
            .with_priority(3),
        )
        .into_any_element()
}
