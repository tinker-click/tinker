//! Camera and microphone for the apps in the main window. The webview asks the
//! permission handler (`lib.rs`) without saying which frame wants them, so a
//! request goes through only just after Tinker's own dialog allowed one
//! (`SysOp::Media`): the widget runtime asks `media_access` right before each
//! `getUserMedia`. An app that calls the browser API directly, skipping the
//! dialog, is refused.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// How long after an allowed `media_access` the webview's request may come.
const WINDOW: Duration = Duration::from_secs(10);

struct Armed {
    audio: Option<Instant>,
    video: Option<Instant>,
}

static ARMED: Mutex<Armed> = Mutex::new(Armed {
    audio: None,
    video: None,
});

/// Tinker's dialog allowed the microphone and/or the camera for an app.
pub fn arm(audio: bool, video: bool) {
    let now = Instant::now();
    let mut armed = ARMED.lock().unwrap_or_else(|e| e.into_inner());
    if audio {
        armed.audio = Some(now);
    }
    if video {
        armed.video = Some(now);
    }
}

/// Whether the webview may grant the camera (`video`) or the microphone now.
/// Each allowance is used once.
pub fn take(video: bool) -> bool {
    let mut armed = ARMED.lock().unwrap_or_else(|e| e.into_inner());
    let slot = if video {
        &mut armed.video
    } else {
        &mut armed.audio
    };
    matches!(slot.take(), Some(at) if at.elapsed() <= WINDOW)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_just_after_the_dialog_and_once() {
        assert!(!take(true));
        arm(true, false);
        assert!(!take(true), "the microphone was allowed, not the camera");
        assert!(take(false));
        assert!(!take(false), "an allowance is used once");
    }
}
