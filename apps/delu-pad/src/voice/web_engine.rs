//! The browser's Web Speech API behind the `SpeechEngine` port (spec §6.1, §6.2).
//!
//! On-device first: when the browser offers `processLocally` the recognizer is told to keep the
//! audio on this computer. A browser without it only has the cloud recognizer (Chrome sends the
//! audio to Google, Safari to Apple), and that engine is offered only after the consent sheet
//! (`VoicePrefs::cloud_consent`). Nothing runs at rest: the recognizer exists from Speak to the
//! end of the session, and its events wake the app through `SpeechWake`.
//!
//! The API is reached through `js_sys::Reflect` rather than typed `web-sys` bindings, which are
//! unstable (they need a `--cfg` for the whole build) and add size for a handful of calls.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use delu_ports::{
    Availability, EndReason, SpeechEngine, SpeechEngineKind, SpeechError, SpeechEvent,
    SpeechOptions, SpeechSegment, SpeechWake, Unavailable,
};
use js_sys::{Function, Reflect};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};

/// Shared with the recognizer's callbacks.
#[derive(Default)]
struct Shared {
    queue: VecDeque<SpeechEvent>,
    stopping: bool,
    cancelled: bool,
    /// When the session started (ms, `Date.now`) and when the last segment ended (ms into it).
    started: f64,
    last_end: u32,
    wake: Option<SpeechWake>,
    /// Pause stops the recognizer and starts it again on resume (the words so far are already
    /// delivered as segments). `paused_end` is set when its `end` arrived while paused; `restart`
    /// when Resume came before that.
    paused: bool,
    paused_end: bool,
    restart: bool,
    /// Milliseconds spent paused, and when the current pause began (`Date.now`).
    paused_total: f64,
    paused_since: f64,
}

impl Shared {
    /// Milliseconds of listening so far, without the pauses.
    fn ran(&self) -> f64 {
        let now = js_sys::Date::now();
        let current = if self.paused {
            now - self.paused_since
        } else {
            0.0
        };
        (now - self.started - self.paused_total - current).max(0.0)
    }
}

impl Shared {
    fn push(&mut self, e: SpeechEvent) {
        self.queue.push_back(e);
        if let Some(w) = &self.wake {
            w();
        }
    }
}

/// The Web Speech engine.
pub(crate) struct WebSpeech {
    shared: Rc<RefCell<Shared>>,
    rec: Option<JsValue>,
    closures: Vec<Closure<dyn FnMut(JsValue)>>,
    /// The person agreed to the browser's cloud recognizer on this device.
    consent: bool,
}

fn constructor() -> Option<Function> {
    let w = web_sys::window()?;
    ["SpeechRecognition", "webkitSpeechRecognition"]
        .iter()
        .find_map(|n| {
            Reflect::get(&w, &JsValue::from_str(n))
                .ok()?
                .dyn_into::<Function>()
                .ok()
        })
}

/// Whether this browser's recognizer can be told to stay on the device.
fn can_process_locally(ctor: &Function) -> bool {
    Reflect::get(ctor, &JsValue::from_str("prototype"))
        .ok()
        .is_some_and(|p| Reflect::has(&p, &JsValue::from_str("processLocally")).unwrap_or(false))
}

impl WebSpeech {
    /// An idle engine. `consent` is the stored answer to the cloud sheet.
    pub(crate) fn new(consent: bool) -> Self {
        Self {
            shared: Rc::default(),
            rec: None,
            closures: Vec::new(),
            consent,
        }
    }

    /// Updates the stored consent (the sheet's "Use it", or Settings).
    #[cfg_attr(
        target_family = "wasm",
        expect(dead_code, reason = "native-only: the browser build never reaches it")
    )]
    pub(crate) fn set_consent(&mut self, on: bool) {
        self.consent = on;
    }

    fn local(&self) -> bool {
        constructor().is_some_and(|c| can_process_locally(&c))
    }

    fn on(&mut self, rec: &JsValue, name: &str, f: impl FnMut(JsValue) + 'static) {
        let c = Closure::<dyn FnMut(JsValue)>::new(f);
        let _ = Reflect::set(rec, &JsValue::from_str(name), c.as_ref());
        self.closures.push(c);
    }

    fn release(&mut self) {
        if let Some(rec) = self.rec.take() {
            for n in ["onstart", "onresult", "onerror", "onend"] {
                let _ = Reflect::set(&rec, &JsValue::from_str(n), &JsValue::NULL);
            }
        }
        self.closures.clear();
    }
}

fn get(v: &JsValue, k: &str) -> JsValue {
    Reflect::get(v, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED)
}

impl SpeechEngine for WebSpeech {
    fn kind(&self) -> SpeechEngineKind {
        if self.local() {
            SpeechEngineKind::WebLocal
        } else {
            SpeechEngineKind::WebBrowserCloud
        }
    }

    fn availability(&self) -> Availability {
        match constructor() {
            None => Availability::Unavailable(Unavailable::NoEngine),
            Some(c) if can_process_locally(&c) => Availability::Ready,
            Some(_) if self.consent => Availability::Ready,
            Some(_) => Availability::NeedsConsent(SpeechEngineKind::WebBrowserCloud),
        }
    }

    fn set_wake(&mut self, wake: SpeechWake) {
        self.shared.borrow_mut().wake = Some(wake);
    }

    fn start(&mut self, options: &SpeechOptions) -> Result<(), SpeechError> {
        if self.rec.is_some() {
            return Err(SpeechError::Busy);
        }
        match self.availability() {
            Availability::Ready => {}
            Availability::NeedsConsent(_) | Availability::NeedsPack => {
                return Err(SpeechError::Unavailable(Unavailable::NoEngine));
            }
            Availability::Unavailable(u) => return Err(SpeechError::Unavailable(u)),
            _ => return Err(SpeechError::Unavailable(Unavailable::NoEngine)),
        }
        let ctor = constructor().ok_or(SpeechError::Unavailable(Unavailable::NoEngine))?;
        let local = can_process_locally(&ctor);
        let rec = Reflect::construct(&ctor, &js_sys::Array::new())
            .map_err(|_| SpeechError::Engine("the recognizer would not start".into()))?;
        let set = |k: &str, v: JsValue| {
            let _ = Reflect::set(&rec, &JsValue::from_str(k), &v);
        };
        set("lang", JsValue::from_str(&options.language));
        set("continuous", JsValue::TRUE);
        set("interimResults", JsValue::TRUE);
        if local {
            set("processLocally", JsValue::TRUE);
        }
        {
            let mut s = self.shared.borrow_mut();
            let wake = s.wake.take();
            *s = Shared::default();
            s.wake = wake;
            s.started = js_sys::Date::now();
        }
        let sh = self.shared.clone();
        self.on(&rec, "onstart", move |_| {
            sh.borrow_mut().push(SpeechEvent::Started)
        });
        let sh = self.shared.clone();
        self.on(&rec, "onresult", move |ev| {
            let results = get(&ev, "results");
            let from = get(&ev, "resultIndex").as_f64().unwrap_or(0.0) as u32;
            let len = get(&results, "length").as_f64().unwrap_or(0.0) as u32;
            let mut s = sh.borrow_mut();
            let mut partial = String::new();
            for i in from..len {
                let Ok(r) = Reflect::get_u32(&results, i) else {
                    continue;
                };
                let Ok(alt) = Reflect::get_u32(&r, 0) else {
                    continue;
                };
                let text = get(&alt, "transcript").as_string().unwrap_or_default();
                let text = text.trim().to_owned();
                if text.is_empty() {
                    continue;
                }
                if get(&r, "isFinal").as_bool().unwrap_or(false) {
                    let now = s.ran() as u32;
                    let pause = now.saturating_sub(s.last_end).min(3_000);
                    let seg = SpeechSegment {
                        text,
                        start_ms: s.last_end,
                        end_ms: now,
                        pause_before_ms: pause,
                        low_confidence: Vec::new(),
                    };
                    s.last_end = now;
                    s.push(SpeechEvent::Segment(seg));
                } else {
                    if !partial.is_empty() {
                        partial.push(' ');
                    }
                    partial.push_str(&text);
                }
            }
            if !partial.is_empty() {
                // The Web Speech API reports no input level: the strokes follow the words arriving.
                let l = 0.35 + 0.1 * (partial.len() % 5) as f32;
                s.push(SpeechEvent::Level(l));
                s.push(SpeechEvent::Partial(partial));
            }
        });
        let sh = self.shared.clone();
        self.on(&rec, "onerror", move |ev| {
            let code = get(&ev, "error").as_string().unwrap_or_default();
            let mut s = sh.borrow_mut();
            let err = match code.as_str() {
                // no speech ends the session below: the card says "Didn't hear anything"
                "no-speech" | "aborted" => return,
                "not-allowed" | "service-not-allowed" => {
                    SpeechError::Unavailable(Unavailable::Blocked)
                }
                "audio-capture" => SpeechError::Unavailable(Unavailable::NoMicrophone),
                "language-not-supported" => SpeechError::Unavailable(Unavailable::NoEngine),
                other => SpeechError::Engine(other.to_owned()),
            };
            s.push(SpeechEvent::Failed(err));
        });
        let sh = self.shared.clone();
        let max = options.max_ms;
        let again = rec.clone();
        self.on(&rec, "onend", move |_| {
            let mut s = sh.borrow_mut();
            if s.cancelled {
                return;
            }
            if s.paused && !s.stopping {
                // the recognizer ended because Pause stopped it: wait for Resume
                s.paused_end = true;
                return;
            }
            if s.restart && !s.stopping {
                s.restart = false;
                if let Ok(f) = get(&again, "start").dyn_into::<Function>() {
                    let _ = f.call0(&again);
                }
                return;
            }
            let ran = s.ran() as u32;
            let reason = if s.stopping {
                EndReason::Stopped
            } else if ran >= max {
                EndReason::MaxLength
            } else if s.last_end == 0 && ran < 10_000 {
                EndReason::NoSpeech
            } else {
                EndReason::Interrupted
            };
            s.push(SpeechEvent::Ended(reason));
        });
        let start = get(&rec, "start")
            .dyn_into::<Function>()
            .map_err(|_| SpeechError::Engine("no start".into()))?;
        start
            .call0(&rec)
            .map_err(|_| SpeechError::Unavailable(Unavailable::Blocked))?;
        self.rec = Some(rec);
        Ok(())
    }

    fn can_pause(&self) -> bool {
        self.rec.is_some()
    }

    fn pause(&mut self) -> bool {
        let Some(rec) = &self.rec else {
            return false;
        };
        {
            let mut s = self.shared.borrow_mut();
            if s.paused || s.stopping {
                return false;
            }
            s.paused = true;
            s.paused_end = false;
            s.paused_since = js_sys::Date::now();
        }
        if let Ok(f) = get(rec, "stop").dyn_into::<Function>() {
            let _ = f.call0(rec);
        }
        true
    }

    fn resume(&mut self) -> Result<(), SpeechError> {
        let Some(rec) = &self.rec else {
            return Err(SpeechError::Engine("no session".into()));
        };
        let ended = {
            let mut s = self.shared.borrow_mut();
            if !s.paused {
                return Ok(());
            }
            s.paused = false;
            s.paused_total += js_sys::Date::now() - s.paused_since;
            let ended = std::mem::take(&mut s.paused_end);
            s.restart = !ended;
            ended
        };
        if ended {
            let f = get(rec, "start")
                .dyn_into::<Function>()
                .map_err(|_| SpeechError::Engine("no start".into()))?;
            f.call0(rec)
                .map_err(|_| SpeechError::Unavailable(Unavailable::Blocked))?;
        }
        Ok(())
    }

    fn stop(&mut self) {
        {
            let mut s = self.shared.borrow_mut();
            s.stopping = true;
            if s.paused && s.paused_end {
                // already stopped by Pause: nothing more will come
                s.push(SpeechEvent::Ended(EndReason::Stopped));
                return;
            }
        }
        if let Some(rec) = &self.rec
            && let Ok(f) = get(rec, "stop").dyn_into::<Function>()
        {
            let _ = f.call0(rec);
        }
    }

    fn cancel(&mut self) {
        {
            let mut s = self.shared.borrow_mut();
            s.cancelled = true;
            s.queue.clear();
        }
        if let Some(rec) = &self.rec
            && let Ok(f) = get(rec, "abort").dyn_into::<Function>()
        {
            let _ = f.call0(rec);
        }
        self.release();
    }

    fn drain(&mut self) -> Vec<SpeechEvent> {
        let events: Vec<SpeechEvent> = self.shared.borrow_mut().queue.drain(..).collect();
        if events
            .iter()
            .any(|e| matches!(e, SpeechEvent::Ended(_) | SpeechEvent::Failed(_)))
        {
            self.release();
        }
        events
    }
}
