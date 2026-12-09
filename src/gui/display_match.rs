//! "Match signal to desktop" and its reverse, "Let the driver scale"
//! (Windows): apply for the session, ask the user to keep it within a
//! countdown, otherwise restore the previous signal. Every
//! driver call runs off the UI thread; closing the window restores.
use super::{ACCENT, App, GOOD, MUTED, WARNING, banner};
use crate::{
    model::Pixels,
    platform::display_mode::{self, Applied},
};
use eframe::egui;
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

/// How long the user has to keep a new signal before it is put back.
pub const CONFIRM_WITHIN: Duration = Duration::from_secs(15);

/// An output whose signal the user asked to match to its desktop.
pub(super) struct MatchRequest {
    pub display: String,
    pub source: String,
    /// The desktop size in the signal's orientation.
    pub size: Pixels,
    /// The reverse: let the driver scale the desktop to the screen's mode.
    pub scale: bool,
}

/// What the display cards need to offer the button.
#[derive(Clone, Copy)]
pub(super) struct MatchOffer {
    /// Example data: shown but never applied.
    pub demo: bool,
    /// Another change is in progress.
    pub busy: bool,
}

enum Step {
    Applying(Receiver<Result<Applied, String>>),
    Confirm {
        // Two Windows display layouts: boxed to keep the enum small.
        applied: Box<Applied>,
        deadline: Instant,
    },
    Finishing {
        kept: bool,
        done: Receiver<Result<(), String>>,
    },
}

pub(super) struct Job {
    display: String,
    /// The signal asked for; once applied, the signal really sent.
    size: Pixels,
    scale: bool,
    step: Step,
}

/// A change waiting for Keep, taken out of its job to be finished.
struct Confirmed {
    display: String,
    size: Pixels,
    scale: bool,
    applied: Box<Applied>,
}

#[derive(Default)]
pub(super) struct DisplayMatch {
    job: Option<Job>,
    /// Last outcome: success flag and message, until dismissed.
    notice: Option<(bool, String)>,
}

impl DisplayMatch {
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }
}

fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (sender, receiver) = mpsc::channel();
    // If the thread cannot start, the receiver reports a disconnect: a failure.
    let _ = std::thread::Builder::new()
        .name("stage-info-display".into())
        .spawn(move || {
            let _ = sender.send(work());
        });
    receiver
}

impl App {
    pub(super) fn match_offer(&self) -> Option<MatchOffer> {
        display_mode::SUPPORTED.then_some(MatchOffer {
            demo: self.demo,
            busy: self.display_match.busy(),
        })
    }

    pub(super) fn start_match(&mut self, request: MatchRequest) {
        if self.demo || self.display_match.busy() {
            return;
        }
        let MatchRequest {
            display,
            source,
            size,
            scale,
        } = request;
        self.display_match.notice = None;
        self.display_match.job = Some(Job {
            display,
            size,
            scale,
            step: Step::Applying(spawn(move || {
                if scale {
                    display_mode::scale(&source, size)
                } else {
                    display_mode::apply(&source, size)
                }
            })),
        });
    }

    /// Keep or restore a confirmed-pending change, on the worker thread.
    fn finish(&mut self, confirmed: Confirmed, keep: bool) {
        let Confirmed {
            display,
            size,
            scale,
            applied,
        } = confirmed;
        let done = spawn(move || {
            if keep {
                // If Windows will not save it, do not leave a half-kept size.
                display_mode::keep(&applied).inspect_err(|_| {
                    let _ = display_mode::restore(&applied);
                })
            } else {
                display_mode::restore(&applied)
            }
        });
        self.display_match.job = Some(Job {
            display,
            size,
            scale,
            step: Step::Finishing { kept: keep, done },
        });
    }

    /// Take the job if it is waiting for confirmation.
    fn take_confirm(&mut self) -> Option<Confirmed> {
        match self.display_match.job.take()? {
            Job {
                display,
                size,
                scale,
                step: Step::Confirm { applied, .. },
            } => Some(Confirmed {
                display,
                size,
                scale,
                applied,
            }),
            other => {
                self.display_match.job = Some(other);
                None
            }
        }
    }

    /// Advance the job: results from the worker and the countdown.
    pub(super) fn poll_match(&mut self, ctx: &egui::Context) {
        let Some(job) = self.display_match.job.as_mut() else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(250));
        let (display, size, scale) = (job.display.clone(), job.size, job.scale);
        match &mut job.step {
            Step::Applying(receiver) => match receiver.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Ok(applied)) => {
                    job.size = applied.size;
                    job.step = Step::Confirm {
                        applied: Box::new(applied),
                        deadline: Instant::now() + CONFIRM_WITHIN,
                    };
                }
                Ok(Err(error)) => {
                    self.end_match(false, format!("{display}: {error}. Nothing was changed."))
                }
                Err(TryRecvError::Disconnected) => {
                    self.end_match(false, format!("{display}: the change could not start."));
                }
            },
            Step::Confirm { deadline, .. } => {
                if Instant::now() >= *deadline
                    && let Some(confirmed) = self.take_confirm()
                {
                    self.finish(confirmed, false);
                }
            }
            Step::Finishing { kept, done } => {
                let kept = *kept;
                match done.try_recv() {
                    Err(TryRecvError::Empty) => {}
                    Ok(Ok(())) if kept => {
                        let what = if scale {
                            format!("the driver now scales the desktop to a {size} signal")
                        } else {
                            format!("the signal is now {size}, matching its desktop")
                        };
                        self.end_match(true, format!("{display}: {what}."));
                    }
                    Ok(Ok(())) => {
                        self.end_match(
                            true,
                            format!("{display}: the previous signal was put back."),
                        );
                    }
                    Ok(Err(error)) => {
                        let what = if kept {
                            "could not be saved, so the previous one was put back"
                        } else {
                            "could not be put back"
                        };
                        self.end_match(false, format!("{display}: the new signal {what}: {error}. Check Windows display settings."));
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.end_match(false, format!("{display}: check Windows display settings; the change did not report back."));
                    }
                }
            }
        }
    }

    fn end_match(&mut self, ok: bool, message: String) {
        self.display_match.job = None;
        self.display_match.notice = Some((ok, message));
        self.refresh();
    }

    /// Countdown dialog while a new signal waits for confirmation.
    pub(super) fn match_dialog(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.display_match.job else {
            return;
        };
        let mut decision = None;
        let title = match &job.step {
            Step::Confirm { .. } => "Keep this signal?",
            _ => "Changing the output signal…",
        };
        egui::Window::new(egui::RichText::new(title).strong())
            .id(egui::Id::new("display-match"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| match &job.step {
                Step::Confirm { deadline, .. } => {
                    let left = deadline.saturating_duration_since(Instant::now()).as_secs() + 1;
                    ui.label(if job.scale {
                        format!(
                            "{}: the output now sends {}, scaled from its desktop by the driver.",
                            job.display, job.size
                        )
                    } else {
                        format!(
                            "{}: the output now sends {}, the same as its desktop.",
                            job.display, job.size
                        )
                    });
                    ui.label(
                        egui::RichText::new(format!("The previous signal comes back in {left} s."))
                            .strong()
                            .color(WARNING),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new("Keep").strong())
                                    .fill(ACCENT),
                            )
                            .clicked()
                        {
                            decision = Some(true);
                        }
                        if ui.button("Put back now").clicked() {
                            decision = Some(false);
                        }
                    });
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("The screen may go dark for a moment.");
                    });
                }
            });
        if let Some(keep) = decision
            && let Some(confirmed) = self.take_confirm()
        {
            self.finish(confirmed, keep);
        }
    }

    pub(super) fn match_notice(&mut self, ui: &mut egui::Ui) {
        let Some((ok, message)) = &self.display_match.notice else {
            return;
        };
        let (color, title) = if *ok {
            (GOOD, "DISPLAY")
        } else {
            (WARNING, "DISPLAY NOT CHANGED")
        };
        banner(ui, color, title, message);
        if ui
            .add(egui::Button::new(egui::RichText::new("Dismiss").color(MUTED)).frame(false))
            .clicked()
        {
            self.display_match.notice = None;
        }
    }

    pub(super) fn dismiss_match_notice(&mut self) {
        self.display_match.notice = None;
    }

    /// Closing the window never leaves an unconfirmed signal behind.
    pub(super) fn restore_unconfirmed(&mut self) {
        if let Some(confirmed) = self.take_confirm() {
            let _ = display_mode::restore(&confirmed.applied);
        }
    }
}

/// The button on a local display card whose desktop and signal differ.
pub(super) fn match_button(
    ui: &mut egui::Ui,
    offer: MatchOffer,
    display: &crate::model::Display,
    duplicated: bool,
) -> Option<MatchRequest> {
    let (size, scale) = match display_mode::signal_for_desktop(display) {
        Some(size) => (size, false),
        None => (display_mode::scaling_offer(display)?, true),
    };
    let reason = display_mode::unavailable_reason(display, duplicated);
    let label = if scale {
        "Let the driver scale to the screen's mode".to_string()
    } else {
        format!("Match signal to desktop ({size})")
    };
    let enabled = reason.is_none() && !offer.demo && !offer.busy;
    let hover = if offer.demo {
        "Not available with example data"
    } else if offer.busy {
        "Another display change is in progress"
    } else {
        reason.unwrap_or(if scale {
            "Turns the graphics driver's scaling back on: the output sends the screen's own \
             mode and the driver scales the desktop to it. The desktop does not change. The \
             screen may go dark for a moment; the previous signal comes back unless you keep \
             it within 15 s."
        } else {
            "Makes this output send its desktop's own size, so the graphics driver stops \
             scaling the picture. The desktop does not change; the screen or switcher must \
             accept that size. The screen may go dark for a moment; the previous signal \
             comes back unless you keep it within 15 s."
        })
    };
    let clicked = ui
        .add_enabled(
            enabled,
            egui::Button::new(egui::RichText::new(label).strong()),
        )
        .on_hover_text(hover)
        .on_disabled_hover_text(hover)
        .clicked();
    (clicked && enabled).then(|| MatchRequest {
        display: display.name.clone(),
        source: display.source.clone().unwrap_or_default(),
        size,
        scale,
    })
}
