//! Runs interactive browser sessions for source challenges and site visits.

use crate::app::{AppCtx, spawn_bg};
use crate::model::{
    BrowserPurpose, BrowserSession, BrowserStatus, Challenge, ChallengeKind, SessionState,
};
use crate::sidecar::challenge_of;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const POLL_INTERVAL: Duration = Duration::from_secs(1);
const LOST_MESSAGE: &str = "The browser window was closed";

type OnceCb = Rc<RefCell<Option<Box<dyn FnOnce()>>>>;

/// Action to take after inspecting a `browser.status` reply for an active session.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    KeepPolling,
    Completed,
    Cancelled,
    ShowError(String),
    Lost,
}

/// Decides what the UI should do with a `browser.status` reply for `opened_id`.
#[must_use]
fn next_step(opened_id: u64, generation_same: bool, status: &BrowserStatus) -> Step {
    if !generation_same {
        return Step::Lost;
    }
    let Some(session) = &status.session else {
        return Step::Lost;
    };
    if session.id != opened_id {
        return Step::Lost;
    }
    match session.state {
        SessionState::Running | SessionState::Unknown => Step::KeepPolling,
        SessionState::Solved | SessionState::Done => Step::Completed,
        SessionState::Cancelled => Step::Cancelled,
        SessionState::TimedOut => Step::ShowError(
            session
                .error
                .clone()
                .unwrap_or_else(|| "Browser check timed out".to_owned()),
        ),
        SessionState::Failed => Step::ShowError(
            session
                .error
                .clone()
                .unwrap_or_else(|| "Browser session failed".to_owned()),
        ),
    }
}

/// Opens a browser window to pass `challenge` and runs `on_solved` once it succeeds.
pub fn solve(ctx: &AppCtx, challenge: Challenge, on_solved: impl FnOnce() + 'static) {
    start_session(
        ctx,
        challenge.url,
        BrowserPurpose::Challenge,
        Some(challenge.kind),
        on_solved,
    );
}

/// Opens the source's website in a browser window and runs `on_done` once the user finishes.
pub fn open_site(ctx: &AppCtx, url: &str, on_done: impl FnOnce() + 'static) {
    start_session(ctx, url.to_owned(), BrowserPurpose::Site, None, on_done);
}

/// Toast for a failed source request; a challenge gets a "Solve in browser" button that runs `retry` once solved.
pub fn report_source_error(
    ctx: &AppCtx,
    prefix: &str,
    err: &anyhow::Error,
    retry: impl Fn() + 'static,
) {
    if let Some(challenge) = challenge_of(err).cloned() {
        let toast = adw::Toast::builder()
            .title(format!("{prefix}: {err}"))
            .button_label("Solve in browser")
            .use_markup(false)
            .timeout(10)
            .build();
        let ctx_c = ctx.clone();
        let retry = Rc::new(retry);
        toast.connect_button_clicked(move |_| {
            let retry_c = Rc::clone(&retry);
            solve(&ctx_c, challenge.clone(), move || retry_c());
        });
        ctx.toast_overlay.add_toast(toast);
    } else {
        ctx.toast(&format!("{prefix}: {err}"));
    }
}

fn show_toast(toast_overlay: &glib::WeakRef<adw::ToastOverlay>, message: &str) {
    if let Some(overlay) = toast_overlay.upgrade() {
        let toast = adw::Toast::builder()
            .title(message)
            .use_markup(false)
            .timeout(4)
            .build();
        overlay.add_toast(toast);
    }
}

fn start_session(
    ctx: &AppCtx,
    url: String,
    purpose: BrowserPurpose,
    kind: Option<ChallengeKind>,
    on_complete: impl FnOnce() + 'static,
) {
    let sc = ctx.sidecar_client();
    let sc_open = sc.clone();
    let ctx_done = ctx.clone();
    spawn_bg(
        move || {
            let res = sc_open.browser_open(&url, purpose, kind);
            let generation = sc_open.spawn_generation();
            (generation, res)
        },
        move |(opened_gen, res)| match res {
            Ok(session) => watch_session(&ctx_done, opened_gen, session, on_complete),
            Err(err) => ctx_done.toast(&err.to_string()),
        },
    );
}

fn banner_text(session: &BrowserSession) -> (String, &'static str) {
    if session.finishes_itself {
        (
            format!(
                "Waiting for the check of {} in the browser window",
                session.host
            ),
            "Cancel",
        )
    } else {
        (
            format!(
                "Finish in the browser window for {}, then press Done",
                session.host
            ),
            "Done",
        )
    }
}

struct SessionGuard {
    done: Cell<bool>,
    in_flight: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
    handler: RefCell<Option<glib::SignalHandlerId>>,
    banner: glib::WeakRef<adw::Banner>,
}

impl SessionGuard {
    fn stop(&self) {
        self.done.set(true);
        if let Some(id) = self.timer.borrow_mut().take() {
            id.remove();
        }
        self.hide_banner();
    }

    fn hide_banner(&self) {
        if let Some(banner) = self.banner.upgrade() {
            if let Some(hid) = self.handler.borrow_mut().take() {
                banner.disconnect(hid);
            }
            banner.set_revealed(false);
        }
    }
}

fn watch_session(
    ctx: &AppCtx,
    opened_gen: u64,
    session: BrowserSession,
    on_complete: impl FnOnce() + 'static,
) {
    let session_id = session.id;
    let finishes_itself = session.finishes_itself;
    let (title, button_label) = banner_text(&session);

    let banner = &ctx.browser_banner;
    banner.set_use_markup(false);
    banner.set_title(&title);
    banner.set_button_label(Some(button_label));
    banner.set_revealed(true);

    let sc = ctx.sidecar_client();
    let on_complete: OnceCb = Rc::new(RefCell::new(Some(Box::new(on_complete))));
    let toast_weak = ctx.toast_overlay.downgrade();
    let window_weak = ctx.window.downgrade();
    let guard = Rc::new(SessionGuard {
        done: Cell::new(false),
        in_flight: Cell::new(false),
        timer: RefCell::new(None),
        handler: RefCell::new(None),
        banner: banner.downgrade(),
    });

    let hid = {
        let guard_c = Rc::clone(&guard);
        let sc_c = sc.clone();
        let toast_c = toast_weak.clone();
        banner.connect_button_clicked(move |_| {
            // "Done" only asks for the end: the polling goes on until the cookies are saved.
            if finishes_itself {
                guard_c.stop();
            } else {
                guard_c.hide_banner();
            }
            let sc_bg = sc_c.clone();
            let guard_done = Rc::clone(&guard_c);
            let toast_done = toast_c.clone();
            spawn_bg(
                move || {
                    if finishes_itself {
                        sc_bg.browser_cancel(session_id)
                    } else {
                        sc_bg.browser_finish(session_id)
                    }
                },
                move |res| {
                    if let Err(err) = res {
                        guard_done.stop();
                        show_toast(&toast_done, &err.to_string());
                    }
                },
            );
        })
    };
    *guard.handler.borrow_mut() = Some(hid);

    let guard_weak = Rc::downgrade(&guard);
    let source_id = glib::timeout_add_local(POLL_INTERVAL, move || {
        let Some(guard_c) = guard_weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if guard_c.done.get()
            || window_weak.upgrade().is_none()
            || guard_c.banner.upgrade().is_none()
        {
            guard_c.stop();
            return glib::ControlFlow::Break;
        }
        if guard_c.in_flight.get() {
            return glib::ControlFlow::Continue;
        }
        guard_c.in_flight.set(true);
        let sc_bg = sc.clone();
        let guard_done = Rc::clone(&guard_c);
        let on_complete_done = Rc::clone(&on_complete);
        let toast_done = toast_weak.clone();
        spawn_bg(
            move || {
                let res = sc_bg.browser_status();
                let same_gen = sc_bg.spawn_generation() == opened_gen;
                (same_gen, res)
            },
            move |(same_gen, res)| {
                guard_done.in_flight.set(false);
                if guard_done.done.get() {
                    return;
                }
                let step = match res {
                    Ok(status) => next_step(session_id, same_gen, &status),
                    Err(_) if !same_gen => Step::Lost,
                    Err(err) => Step::ShowError(err.to_string()),
                };
                match step {
                    Step::KeepPolling => {}
                    Step::Completed => {
                        guard_done.stop();
                        if let Some(cb) = on_complete_done.borrow_mut().take() {
                            cb();
                        }
                    }
                    Step::Cancelled => guard_done.stop(),
                    Step::ShowError(msg) => {
                        guard_done.stop();
                        show_toast(&toast_done, &msg);
                    }
                    Step::Lost => {
                        guard_done.stop();
                        show_toast(&toast_done, LOST_MESSAGE);
                    }
                }
            },
        );
        glib::ControlFlow::Continue
    });
    *guard.timer.borrow_mut() = Some(source_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_with(session: Option<BrowserSession>) -> BrowserStatus {
        BrowserStatus {
            browser: None,
            configured_path: None,
            error: None,
            session,
        }
    }

    fn session(id: u64, state: SessionState, error: Option<&str>) -> BrowserSession {
        BrowserSession {
            id,
            state,
            url: "https://example.com".to_owned(),
            host: "example.com".to_owned(),
            purpose: BrowserPurpose::Challenge,
            finishes_itself: true,
            error: error.map(str::to_owned),
        }
    }

    #[test]
    fn next_step_handles_every_branch() {
        let running = status_with(Some(session(7, SessionState::Running, None)));
        assert_eq!(next_step(7, false, &running), Step::Lost);
        assert_eq!(next_step(7, true, &status_with(None)), Step::Lost);
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(8, SessionState::Running, None)))
            ),
            Step::Lost
        );
        assert_eq!(next_step(7, true, &running), Step::KeepPolling);
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(7, SessionState::Unknown, None)))
            ),
            Step::KeepPolling
        );
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(7, SessionState::Solved, None)))
            ),
            Step::Completed
        );
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(7, SessionState::Done, None)))
            ),
            Step::Completed
        );
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(7, SessionState::Cancelled, None)))
            ),
            Step::Cancelled
        );
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(
                    7,
                    SessionState::TimedOut,
                    Some("Timed out after 5m")
                )))
            ),
            Step::ShowError("Timed out after 5m".to_owned())
        );
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(7, SessionState::TimedOut, None)))
            ),
            Step::ShowError("Browser check timed out".to_owned())
        );
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(7, SessionState::Failed, Some("No browser"))))
            ),
            Step::ShowError("No browser".to_owned())
        );
        assert_eq!(
            next_step(
                7,
                true,
                &status_with(Some(session(7, SessionState::Failed, None)))
            ),
            Step::ShowError("Browser session failed".to_owned())
        );
    }
}
