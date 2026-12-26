// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server tui`: a terminal UI for a running server (cargo feature
//! `tui`, on by default).
//!
//! It is a client of the server's HTTP API with one API key, as any other
//! client is: it opens no data directory, catalog or master key, so the
//! server's scopes, tenant bounds and audit log apply to everything it
//! shows. It reads only: the key's tenant's vCons as the API lists them
//! (uuid, version and times), one vCon's masked view (`?view=masked`,
//! no content), and a part of it when a reveal key asks for it
//! (`?reveal=<part>`, recorded in the audit log). For a tenant that
//! requires consent, a read the server refuses for want of a purpose asks
//! for one at a prompt and goes again with it, and `c` shows the vCon's
//! consent record (`GET /vcons/{uuid}/consent`).
//!
//! The parts: [`state`] is the state machine, [`view`] draws a state,
//! [`keys`] is the one table of bindings, and [`client`] is the API behind
//! a trait. This module joins them to a real terminal.

pub mod client;
pub mod keys;
pub mod state;
pub mod view;

#[cfg(test)]
mod page_tests;
#[cfg(test)]
mod screens;

use std::io::IsTerminal;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::crossterm::event::{self, Event as Input, KeyCode, KeyEventKind, KeyModifiers};
use time::OffsetDateTime;

use crate::mcp::stdio::ClientConfig;
use client::{Api, HttpApi};
use state::{Action, Effect, Event, State, Typed};
use view::Theme;

/// How long the loop waits for a key before it looks for an answer.
const TICK: Duration = Duration::from_millis(100);

/// What a terminal event asks of the state: a bound key's action when the
/// key goes down, or the new size. Releases, repeats of a release, the
/// mouse, focus and paste are nothing.
#[must_use]
pub fn translate(input: &Input) -> Option<Event> {
    match input {
        Input::Key(key) if key.kind != KeyEventKind::Release => {
            keys::action(key.code, key.modifiers).map(Event::Action)
        }
        Input::Resize(columns, lines) => Some(Event::Resize(*columns, *lines)),
        _ => None,
    }
}

/// What a terminal event asks of the state while a prompt for a purpose is
/// open: the keys are text. A character is typed, Backspace erases, Enter
/// states the purpose and Esc leaves it; Ctrl-C still quits. The size is
/// as in [`translate`], and everything else is nothing.
#[must_use]
pub fn translate_typing(input: &Input) -> Option<Event> {
    match input {
        Input::Key(key) if key.kind != KeyEventKind::Release => {
            let held = key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            match key.code {
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    Some(Event::Action(Action::Quit))
                }
                KeyCode::Enter => Some(Event::Type(Typed::Submit)),
                KeyCode::Esc => Some(Event::Type(Typed::Cancel)),
                KeyCode::Backspace => Some(Event::Type(Typed::Erase)),
                KeyCode::Char(c) if !held => Some(Event::Type(Typed::Char(c))),
                _ => None,
            }
        }
        other => translate(other),
    }
}

/// Runs the UI on this process's terminal until the user quits.
///
/// The terminal is put back on every way out: a normal quit, an error, and
/// a panic (through the hook `ratatui::try_init` installs).
///
/// # Errors
///
/// A sentence naming what failed: no terminal ([`require_terminal`]), the
/// key file, the CA file, or the terminal. It never holds the token.
pub fn run(config: &ClientConfig) -> Result<(), String> {
    // First, so that no key is read for a run that cannot start.
    require_terminal(
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
    )?;
    let api: Arc<dyn Api> = Arc::new(HttpApi::new(config)?);
    let theme = view::theme(
        std::env::var("NO_COLOR").ok().as_deref(),
        std::env::var("TERM").ok().as_deref(),
    );
    with_terminal(|terminal| {
        let (answers, inbox) = mpsc::channel();
        let mut requests = Requests::new(Arc::clone(&api), answers);
        let ended = drive(
            terminal,
            &client::base(&config.url),
            theme,
            &mut Keyboard,
            &inbox,
            &mut |effects: Vec<Effect>| requests.send(effects),
            &OffsetDateTime::now_utc,
        );
        // Before the process exits, every request's thread has ended and
        // dropped its clone of the client: a thread still ending while the
        // process exits can crash it.
        requests.finish();
        ended.map(|_| ())
    })?
}

/// Runs `body` with this process's terminal taken for a UI (keys one at a
/// time and not echoed, the alternate screen), and puts the terminal back
/// when `body` returns and when it panics (through the hook
/// `ratatui::try_init` installs, which runs before the panic's message is
/// written). Returns what `body` returned.
///
/// It is the one place the terminal is taken and put back, apart from the
/// UI's loop, so that a test can put a body of its own on a terminal
/// (`tests/tui_terminal.rs`).
///
/// # Errors
///
/// A sentence with the terminal's error when it cannot be taken; `body`
/// has then not run.
pub fn with_terminal<T>(
    body: impl FnOnce(&mut ratatui::DefaultTerminal) -> T,
) -> Result<T, String> {
    let mut terminal = ratatui::try_init().map_err(|e| format!("the terminal: {e}"))?;
    let value = body(&mut terminal);
    ratatui::restore();
    Ok(value)
}

/// Whether the UI can start: it reads keys from standard input and draws
/// on standard output, so each must be a terminal. `input` and `output`
/// say whether they are.
///
/// # Errors
///
/// A sentence that says a terminal is required, which of the two is not
/// one, and what to do.
pub fn require_terminal(input: bool, output: bool) -> Result<(), String> {
    let what = match (input, output) {
        (true, true) => return Ok(()),
        (false, true) => "standard input is not one",
        (true, false) => "standard output is not one",
        (false, false) => "standard input and standard output are not one",
    };
    Err(format!(
        "a terminal is required: {what}; run it in a terminal, not through a pipe, a redirect or a job without one"
    ))
}

/// Where the terminal's events come from: the keyboard in [`run`], a
/// script in tests.
pub trait Inputs {
    /// The next event, or `None` when none arrives within `wait`.
    ///
    /// # Errors
    ///
    /// The terminal's error when it cannot be read.
    fn next(&mut self, wait: Duration) -> std::io::Result<Option<Input>>;
}

/// This process's terminal.
struct Keyboard;

impl Inputs for Keyboard {
    fn next(&mut self, wait: Duration) -> std::io::Result<Option<Input>> {
        if event::poll(wait)? {
            event::read().map(Some)
        } else {
            Ok(None)
        }
    }
}

/// The loop: applies every answer in `inbox`, draws, waits one tick for an
/// event and applies it, until the state says quit. Each request the state
/// asks for goes to `dispatch`, whose answer comes back through `inbox`;
/// `now` is the clock. Returns the state at the end.
///
/// # Errors
///
/// A sentence with the terminal's error when it cannot be drawn or read.
pub fn drive<B: Backend>(
    terminal: &mut Terminal<B>,
    server: &str,
    theme: Theme,
    inputs: &mut dyn Inputs,
    inbox: &Receiver<Event>,
    dispatch: &mut dyn FnMut(Vec<Effect>),
    now: &dyn Fn() -> OffsetDateTime,
) -> Result<State, String> {
    let size = terminal.size().map_err(|e| format!("the terminal: {e}"))?;
    let (mut state, first) = State::new(server, (size.width, size.height));
    dispatch(first);
    while !state.quit {
        while let Ok(event) = inbox.try_recv() {
            dispatch(state.step(event, now()));
        }
        terminal
            .draw(|frame| view::draw(frame, &state, theme))
            .map_err(|e| format!("the terminal: {e}"))?;
        let input = inputs
            .next(TICK)
            .map_err(|e| format!("the terminal: {e}"))?;
        let translated = input.as_ref().and_then(|input| {
            if state.prompt.is_some() {
                translate_typing(input)
            } else {
                translate(input)
            }
        });
        if let Some(event) = translated {
            dispatch(state.step(event, now()));
        }
    }
    Ok(state)
}

/// The UI's requests, each on a thread of its own that sends its answer to
/// the UI's inbox.
struct Requests {
    api: Arc<dyn Api>,
    answers: Sender<Event>,
    running: Vec<std::thread::JoinHandle<()>>,
}

impl Requests {
    fn new(api: Arc<dyn Api>, answers: Sender<Event>) -> Self {
        Self {
            api,
            answers,
            running: Vec::new(),
        }
    }

    /// Starts each request on a thread that sends its answer to the inbox,
    /// and joins the threads of the requests that have ended, so a long
    /// session keeps only the handles of those under way.
    fn send(&mut self, effects: Vec<Effect>) {
        let (ended, running): (Vec<_>, Vec<_>) = std::mem::take(&mut self.running)
            .into_iter()
            .partition(std::thread::JoinHandle::is_finished);
        self.running = running;
        for handle in ended {
            // A request's thread only sends its answer; a panic in it has
            // already been reported on stderr, and the UI goes on.
            drop(handle.join());
        }
        for effect in effects {
            let api = Arc::clone(&self.api);
            let answers = self.answers.clone();
            self.running.push(std::thread::spawn(move || {
                // The receiver is gone only when the UI has quit; the answer
                // then has no reader.
                drop(answers.send(client::perform(api.as_ref(), &effect)));
            }));
        }
    }

    /// The UI's exit: ends every request under way ([`Api::close`]) and
    /// joins every request's thread, so that none still holds the client
    /// when the process exits.
    fn finish(self) {
        self.api.close();
        for handle in self.running {
            drop(handle.join());
        }
    }

    #[cfg(test)]
    fn under_way(&self) -> usize {
        self.running.len()
    }

    #[cfg(test)]
    fn all_ended(&self) -> bool {
        self.running
            .iter()
            .all(std::thread::JoinHandle::is_finished)
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{
        Event as Input, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
    };

    use std::collections::VecDeque;
    use std::sync::mpsc;
    use std::time::Duration;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use time::OffsetDateTime;
    use time::macros::datetime;

    use super::client::{self, Api};
    use super::state::{
        Action, ApiError, ConsentRecord, ConsentRefusal, Effect, Event, KeyInfo, Page, Row, State,
        Typed, View,
    };
    use super::view::Theme;
    use super::{Inputs, drive, translate, translate_typing};

    const NOW: OffsetDateTime = datetime!(2026-11-10 01:20:00 UTC);

    fn row(n: u8) -> Row {
        Row {
            uuid: format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc{n:02}"),
            stored_at: "2026-10-25T12:00:00Z".to_owned(),
            updated_at: "2026-10-25T12:30:00Z".to_owned(),
            version: format!("4f0c4b0a1d2e3f405162738495a6b7{n:02}"),
        }
    }

    /// A server with a reader key and two vCons.
    struct TwoVcons;

    impl Api for TwoVcons {
        fn key(&self) -> Result<KeyInfo, ApiError> {
            Ok(KeyInfo {
                id: "0123456789abcdef".to_owned(),
                tenant: Some("t_example".to_owned()),
                scopes: vec!["read".to_owned()],
            })
        }

        fn page(&self, _cursor: Option<&str>, _purpose: Option<&str>) -> Result<Page, ApiError> {
            Ok(Page {
                vcons: vec![row(0), row(1)],
                next: None,
            })
        }

        fn masked(&self, _uuid: &str, _purpose: Option<&str>) -> Result<Vec<String>, ApiError> {
            Ok(vec!["Masked view".to_owned()])
        }

        fn reveal(
            &self,
            _uuid: &str,
            _part: crate::reveal::Part,
            _purpose: Option<&str>,
        ) -> Result<String, ApiError> {
            Ok("{}".to_owned())
        }

        fn consent(&self, _uuid: &str) -> Result<Option<ConsentRecord>, ApiError> {
            Ok(None)
        }
    }

    /// Keys from a list. When the list ends the input fails, so a loop that
    /// does not end on quit fails its test instead of hanging.
    struct Script(VecDeque<KeyCode>);

    impl Inputs for Script {
        fn next(&mut self, _wait: Duration) -> std::io::Result<Option<Input>> {
            let code = self
                .0
                .pop_front()
                .ok_or_else(|| std::io::Error::other("the script ended"))?;
            Ok(Some(key(code, KeyEventKind::Press)))
        }
    }

    /// Runs the loop on a test terminal with `keys`, each request answered
    /// at once by [`TwoVcons`], and returns the result and the last frame.
    fn driven(keys: &[KeyCode]) -> (Result<State, String>, String) {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("a terminal");
        let (answers, inbox) = mpsc::channel();
        let mut dispatch = |effects: Vec<Effect>| {
            for effect in effects {
                answers
                    .send(client::perform(&TwoVcons, &effect))
                    .expect("the loop holds the receiver");
            }
        };
        let result = drive(
            &mut terminal,
            "https://vcon.example.com:8443",
            Theme { color: false },
            &mut Script(keys.iter().copied().collect()),
            &inbox,
            &mut dispatch,
            &|| NOW,
        );
        let buffer = terminal.backend().buffer();
        let frame = buffer
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        (result, frame)
    }

    #[test]
    fn the_loop_applies_answers_and_keys_in_order_and_ends_on_quit() {
        let (result, frame) = driven(&[KeyCode::Down, KeyCode::Enter, KeyCode::Char('q')]);
        let state = result.expect("the loop ends on q");
        assert_eq!(state.view, View::Detail, "Enter opened the detail view");
        assert_eq!(
            state.detail,
            Some(row(1).uuid),
            "both answers were applied before Down, so Down moved to the second vCon"
        );
        assert!(
            frame.contains(&format!("vCon {}", row(1).uuid)),
            "the last frame drawn is the detail view: {frame}"
        );
    }

    fn key(code: KeyCode, kind: KeyEventKind) -> Input {
        Input::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind))
    }

    #[test]
    fn the_loop_stops_with_the_terminals_error_when_input_fails() {
        let (result, _) = driven(&[KeyCode::Down]);
        assert_eq!(
            result,
            Err("the terminal: the script ended".to_owned()),
            "the error is returned, with what it is about"
        );
    }

    #[test]
    fn the_loop_stamps_answers_with_the_clock_it_is_given() {
        let (result, _) = driven(&[KeyCode::Char('q')]);
        assert_eq!(
            result.expect("the loop ends on q").as_of,
            Some(NOW),
            "the list was read at the time the clock said"
        );
    }

    /// A server of a tenant that requires consent: it reads a masked view
    /// only for the purpose `support`.
    struct Consenting;

    impl Api for Consenting {
        fn key(&self) -> Result<KeyInfo, ApiError> {
            TwoVcons.key()
        }

        fn page(&self, cursor: Option<&str>, purpose: Option<&str>) -> Result<Page, ApiError> {
            TwoVcons.page(cursor, purpose)
        }

        fn masked(&self, _uuid: &str, purpose: Option<&str>) -> Result<Vec<String>, ApiError> {
            match purpose {
                None => Err(ApiError::Consent(ConsentRefusal::PurposeRequired)),
                Some("support") => Ok(vec!["Masked view".to_owned()]),
                Some(_) => Err(ApiError::Consent(ConsentRefusal::PurposeNotAllowed)),
            }
        }

        fn reveal(
            &self,
            _uuid: &str,
            _part: crate::reveal::Part,
            _purpose: Option<&str>,
        ) -> Result<String, ApiError> {
            Ok("{}".to_owned())
        }

        fn consent(&self, uuid: &str) -> Result<Option<ConsentRecord>, ApiError> {
            TwoVcons.consent(uuid)
        }
    }

    /// Keys and other terminal events from a list; the input fails when it
    /// ends.
    struct Events(VecDeque<Input>);

    impl Inputs for Events {
        fn next(&mut self, _wait: Duration) -> std::io::Result<Option<Input>> {
            self.0
                .pop_front()
                .map(Some)
                .ok_or_else(|| std::io::Error::other("the script ended"))
        }
    }

    /// Runs the loop against [`Consenting`] with `events`.
    fn drive_consenting(events: Vec<Input>) -> (Result<State, String>, String) {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("a terminal");
        let (answers, inbox) = mpsc::channel();
        let mut dispatch = |effects: Vec<Effect>| {
            for effect in effects {
                answers
                    .send(client::perform(&Consenting, &effect))
                    .expect("the loop holds the receiver");
            }
        };
        let result = drive(
            &mut terminal,
            "https://vcon.example.com:8443",
            Theme { color: false },
            &mut Events(events.into()),
            &inbox,
            &mut dispatch,
            &|| NOW,
        );
        let frame = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        (result, frame)
    }

    fn presses(codes: &[KeyCode]) -> Vec<Input> {
        codes
            .iter()
            .map(|code| key(*code, KeyEventKind::Press))
            .collect()
    }

    #[test]
    fn a_purpose_typed_at_the_prompt_reads_the_masked_view_the_server_refused() {
        // `q` and `r` are keys of the detail view and text at the prompt.
        let mut codes = vec![KeyCode::Enter, KeyCode::Char('q'), KeyCode::Char('r')];
        codes.extend([KeyCode::Backspace, KeyCode::Backspace]);
        codes.extend("support".chars().map(KeyCode::Char));
        codes.extend([KeyCode::Enter, KeyCode::Char('q')]);
        let (result, frame) = drive_consenting(presses(&codes));
        let state = result.expect("the loop ends on the q after the prompt closed");
        assert_eq!(
            state.purpose.as_deref(),
            Some("support"),
            "the purpose typed is the session's"
        );
        assert!(
            frame.contains("Masked view"),
            "the view was read with it: {frame}"
        );
    }

    #[test]
    fn text_typed_at_the_prompt_is_not_a_key_and_ctrl_c_quits() {
        let mut events = presses(&[KeyCode::Enter, KeyCode::Char('q')]);
        events.push(Input::Key(KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
        )));
        let (result, frame) = drive_consenting(events);
        let state = result.expect("Ctrl-C ends the loop");
        assert_eq!(
            state.prompt.map(|p| p.text),
            Some("q".to_owned()),
            "the q was typed, not obeyed"
        );
        assert!(
            frame.contains("Purpose of this read, then Enter: q_"),
            "the prompt shows it: {frame}"
        );
    }

    #[test]
    fn at_the_prompt_a_character_is_typed_and_enter_esc_and_backspace_are_its_own() {
        for (code, wanted) in [
            (KeyCode::Char('x'), Some(Event::Type(Typed::Char('x')))),
            (KeyCode::Enter, Some(Event::Type(Typed::Submit))),
            (KeyCode::Esc, Some(Event::Type(Typed::Cancel))),
            (KeyCode::Backspace, Some(Event::Type(Typed::Erase))),
            (KeyCode::Down, None),
        ] {
            assert_eq!(
                translate_typing(&key(code, KeyEventKind::Press)),
                wanted,
                "{code:?}"
            );
        }
        assert_eq!(
            translate_typing(&Input::Key(KeyEvent::new(
                KeyCode::Char('x'),
                KeyModifiers::CONTROL
            ))),
            None,
            "a held Ctrl makes a key no text"
        );
        assert_eq!(
            translate_typing(&Input::Resize(100, 30)),
            Some(Event::Resize(100, 30)),
            "a resize still counts"
        );
    }

    #[test]
    fn a_bound_key_going_down_is_its_action() {
        assert_eq!(
            translate(&key(KeyCode::Char('q'), KeyEventKind::Press)),
            Some(Event::Action(Action::Quit)),
            "q quits"
        );
    }

    #[test]
    fn a_held_key_repeats_its_action() {
        assert_eq!(
            translate(&key(KeyCode::Down, KeyEventKind::Repeat)),
            Some(Event::Action(Action::Down)),
            "holding Down keeps moving"
        );
    }

    #[test]
    fn a_key_coming_up_is_nothing() {
        assert_eq!(
            translate(&key(KeyCode::Char('q'), KeyEventKind::Release)),
            None,
            "a terminal that reports releases must not act twice"
        );
    }

    #[test]
    fn an_unbound_key_is_nothing() {
        assert_eq!(
            translate(&key(KeyCode::Char('x'), KeyEventKind::Press)),
            None,
            "x is not bound"
        );
    }

    #[test]
    fn a_resize_carries_the_new_size() {
        assert_eq!(
            translate(&Input::Resize(132, 43)),
            Some(Event::Resize(132, 43)),
            "columns, then lines"
        );
    }

    #[test]
    fn focus_and_paste_are_nothing() {
        assert_eq!(
            translate(&Input::FocusGained),
            None,
            "focus changes nothing"
        );
        assert_eq!(
            translate(&Input::Paste("q".to_owned())),
            None,
            "pasted text is not typed keys"
        );
    }

    // The threads of the UI's requests: the exit ends and joins each.

    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Instant;

    use super::Requests;

    /// How long a [`Held`] request waits for [`Api::close`] before it gives
    /// up by itself, so that a test whose exit never closes it still ends.
    const HELD_AT_MOST: Duration = Duration::from_secs(20);

    /// A server whose key request answers only once the client is closed;
    /// its other requests answer at once. It counts the requests begun.
    #[derive(Default)]
    struct Held {
        state: Mutex<(bool, usize)>,
        changed: Condvar,
    }

    impl Held {
        fn begun(&self) -> usize {
            self.state.lock().expect("the state").1
        }

        fn closed(&self) -> bool {
            self.state.lock().expect("the state").0
        }

        fn begin(&self) {
            self.state.lock().expect("the state").1 += 1;
            self.changed.notify_all();
        }

        /// Waits until `n` requests have begun, at most 10 s.
        fn wait_begun(&self, n: usize) {
            let guard = self.state.lock().expect("the state");
            let (guard, _) = self
                .changed
                .wait_timeout_while(guard, Duration::from_secs(10), |s| s.1 < n)
                .expect("the state");
            assert!(guard.1 >= n, "{n} requests began: {}", guard.1);
        }
    }

    impl Api for Held {
        fn key(&self) -> Result<KeyInfo, ApiError> {
            self.begin();
            let guard = self.state.lock().expect("the state");
            let (guard, _) = self
                .changed
                .wait_timeout_while(guard, HELD_AT_MOST, |s| !s.0)
                .expect("the state");
            drop(guard);
            Err(ApiError::Unreachable("closed".to_owned()))
        }

        fn page(&self, _cursor: Option<&str>, _purpose: Option<&str>) -> Result<Page, ApiError> {
            self.begin();
            TwoVcons.page(None, None)
        }

        fn masked(&self, _uuid: &str, _purpose: Option<&str>) -> Result<Vec<String>, ApiError> {
            self.begin();
            Ok(Vec::new())
        }

        fn reveal(
            &self,
            _uuid: &str,
            _part: crate::reveal::Part,
            _purpose: Option<&str>,
        ) -> Result<String, ApiError> {
            self.begin();
            Ok(String::new())
        }

        fn consent(&self, _uuid: &str) -> Result<Option<ConsentRecord>, ApiError> {
            self.begin();
            Ok(None)
        }

        fn close(&self) {
            self.state.lock().expect("the state").0 = true;
            self.changed.notify_all();
        }
    }

    /// Requests on `held`, with the inbox their answers reach.
    fn requests(held: &Arc<Held>) -> (Requests, mpsc::Receiver<Event>) {
        let (answers, inbox) = mpsc::channel();
        let api: Arc<dyn Api> = held.clone();
        (Requests::new(api, answers), inbox)
    }

    // Success.

    #[test]
    fn finish_ends_a_request_under_way_and_joins_its_thread() {
        let held = Arc::new(Held::default());
        let (mut running, _inbox) = requests(&held);
        running.send(vec![Effect::FetchKey]);
        held.wait_begun(1);
        let began = Instant::now();
        running.finish();
        assert!(held.closed(), "the exit closed the client");
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "the request ended when the client closed: {:?}",
            began.elapsed()
        );
        assert_eq!(
            Arc::strong_count(&held),
            1,
            "every request's thread has ended and dropped its clone of the client"
        );
    }

    #[test]
    fn finish_joins_requests_that_have_answered() {
        let held = Arc::new(Held::default());
        let (mut running, inbox) = requests(&held);
        running.send(vec![
            Effect::FetchPage(None, None),
            Effect::FetchPage(None, None),
        ]);
        for _ in 0..2 {
            let answer = inbox
                .recv_timeout(Duration::from_secs(10))
                .expect("an answer");
            assert!(matches!(answer, Event::Page(Ok(_))), "a page: {answer:?}");
        }
        running.finish();
        assert_eq!(
            Arc::strong_count(&held),
            1,
            "no request's thread holds the client"
        );
    }

    #[test]
    fn each_request_answers_to_the_inbox() {
        let held = Arc::new(Held::default());
        let (mut running, inbox) = requests(&held);
        running.send(vec![Effect::FetchPage(None, None)]);
        let answer = inbox
            .recv_timeout(Duration::from_secs(10))
            .expect("an answer");
        assert!(matches!(answer, Event::Page(Ok(_))), "a page: {answer:?}");
        running.finish();
    }

    // Failure.

    #[test]
    fn finish_ends_requests_whose_inbox_is_gone() {
        // The UI has quit and dropped its inbox: the answers have no reader.
        let held = Arc::new(Held::default());
        let (mut running, inbox) = requests(&held);
        drop(inbox);
        running.send(vec![Effect::FetchKey, Effect::FetchPage(None, None)]);
        held.wait_begun(2);
        running.finish();
        assert_eq!(
            Arc::strong_count(&held),
            1,
            "every thread ended though no one read its answer"
        );
    }

    #[test]
    fn finish_ends_several_requests_under_way_together() {
        let held = Arc::new(Held::default());
        let (mut running, _inbox) = requests(&held);
        running.send(vec![Effect::FetchKey, Effect::FetchKey, Effect::FetchKey]);
        held.wait_begun(3);
        let began = Instant::now();
        running.finish();
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "one close ended them all: {:?}",
            began.elapsed()
        );
        assert_eq!(Arc::strong_count(&held), 1, "all three threads ended");
    }

    // Edge.

    #[test]
    fn finish_with_no_request_closes_the_client() {
        let held = Arc::new(Held::default());
        let (running, _inbox) = requests(&held);
        running.finish();
        assert!(held.closed(), "closed");
        assert_eq!(Arc::strong_count(&held), 1, "nothing holds the client");
    }

    #[test]
    fn send_joins_the_threads_of_requests_that_have_ended() {
        // A long session sends many requests: the ended ones are joined as
        // it goes, so their handles do not pile up until the exit.
        let held = Arc::new(Held::default());
        let (mut running, inbox) = requests(&held);
        running.send(vec![Effect::FetchPage(None, None); 3]);
        for _ in 0..3 {
            inbox
                .recv_timeout(Duration::from_secs(10))
                .expect("an answer");
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while !running.all_ended() {
            assert!(Instant::now() < deadline, "the three threads end");
            std::thread::yield_now();
        }
        running.send(vec![Effect::FetchPage(None, None)]);
        assert!(
            running.under_way() <= 1,
            "the three ended threads were joined: {} kept",
            running.under_way()
        );
        running.finish();
    }

    #[test]
    fn an_empty_send_starts_no_thread() {
        let held = Arc::new(Held::default());
        let (mut running, _inbox) = requests(&held);
        running.send(Vec::new());
        assert_eq!(running.under_way(), 0, "no thread");
        assert_eq!(held.begun(), 0, "no request");
        running.finish();
    }
}
