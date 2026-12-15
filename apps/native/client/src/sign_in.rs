//! Sign-in code entry: the code alphabet, the "Resend code" cooldown and the
//! wait once the API's code limit is reached, shared by every desktop
//! client's sign-in screen.

use std::time::Duration;

/// "Resend code" waits this long after each code is sent.
pub const RESEND_COOLDOWN: Duration = Duration::from_secs(60);
/// The API allows three codes per 15 minutes: one code plus at most two
/// resends per email entry. Its `resendsRemaining` replaces this count when
/// present, and its 429 says how long a limited requester waits.
pub const MAX_RESENDS: u8 = 2;

/// Response from `POST /api/auth/email/request`. Optional fields fall back to
/// the client defaults when talking to an older API or test fixture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeChallenge {
    pub challenge_id: String,
    pub resend_after_seconds: Option<u64>,
    pub resends_remaining: Option<u8>,
    pub reused: bool,
}

impl CodeChallenge {
    pub fn fresh(challenge_id: impl Into<String>) -> Self {
        Self {
            challenge_id: challenge_id.into(),
            resend_after_seconds: None,
            resends_remaining: None,
            reused: false,
        }
    }

    /// Wait before "Resend code" is available again. Once no resends remain,
    /// the server reports the wait until it allows another code, which may
    /// be hours.
    pub fn resend_cooldown(&self) -> Duration {
        self.resend_after_seconds
            .map(Duration::from_secs)
            .unwrap_or(RESEND_COOLDOWN)
    }

    /// Resends still allowed in the current window.
    pub fn next_resends_remaining(&self, previous: u8, resend: bool) -> u8 {
        self.resends_remaining.unwrap_or_else(|| {
            if resend {
                previous.saturating_sub(1)
            } else {
                MAX_RESENDS
            }
        })
    }

    /// Status line under the code field when a code was resent or reused.
    pub fn status_notice(&self, resend: bool, resends_remaining: u8) -> Option<&'static str> {
        if self.reused {
            if resends_remaining > 0 && !self.resend_cooldown().is_zero() {
                Some(
                    "We already sent a code to this email. Enter it below, or wait a moment to request a new one.",
                )
            } else {
                Some("We already sent a code to this email. Enter it below.")
            }
        } else if resend {
            Some("New code sent. Previous codes are no longer valid.")
        } else {
            None
        }
    }
}

/// Web's sign-in code cleanup: uppercase, drop anything outside the code
/// alphabet (spaces, dashes), then keep six characters.
pub fn clean_sign_in_code(code: &mut String) {
    code.make_ascii_uppercase();
    code.retain(|character| "ABCDEFGHJKMNPQRSTWXYZ23456789".contains(character));
    code.truncate(6);
}

/// How long "Resend code" still waits, `elapsed` after the latest code.
pub fn resend_wait(elapsed: Duration) -> Option<Duration> {
    resend_wait_for(RESEND_COOLDOWN, elapsed)
}

/// How long "Resend code" still waits for a specific server-reported cooldown.
pub fn resend_wait_for(cooldown: Duration, elapsed: Duration) -> Option<Duration> {
    cooldown.checked_sub(elapsed).filter(|wait| !wait.is_zero())
}

/// "Resend code in 0:42" (whole seconds rounded up), and how long until the
/// shown second changes.
pub fn resend_countdown(wait: Duration) -> (String, Duration) {
    let (wait, next) = wait_countdown(wait);
    (format!("Resend code in {wait}"), next)
}

/// While no resends remain, how long until the server allows another code,
/// `elapsed` after the latest one. The new-code actions stay hidden behind
/// [`limit_hint`] until it ends; then the server decides again.
pub fn limit_wait(
    resends_remaining: u8,
    cooldown: Duration,
    elapsed: Duration,
) -> Option<Duration> {
    if resends_remaining == 0 {
        resend_wait_for(cooldown, elapsed)
    } else {
        None
    }
}

/// Shown in place of "Resend code" while [`limit_wait`] runs, and how long
/// until its text changes.
pub fn limit_hint(wait: Duration) -> (String, Duration) {
    let (wait, next) = wait_countdown(wait);
    (
        format!(
            "Still didn\u{2019}t get it? Check your spam folder. You can request a new code in {wait}."
        ),
        next,
    )
}

/// The API refused another code (429) and said how long to wait.
pub fn too_many_codes(retry_after: Option<Duration>) -> String {
    match retry_after.filter(|wait| !wait.is_zero()) {
        Some(wait) => format!(
            "Too many codes requested. Try again in {}.",
            wait_countdown(wait).0
        ),
        None => "Too many codes requested. Try again later.".into(),
    }
}

/// A wait as people read it: "12:34" under an hour (whole seconds rounded
/// up), otherwise "4h 12m" or "4h" (whole minutes rounded up), and how long
/// until the shown text changes.
pub fn wait_countdown(wait: Duration) -> (String, Duration) {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    if seconds < 3600 {
        return (
            format!("{}:{:02}", seconds / 60, seconds % 60),
            wait.saturating_sub(Duration::from_secs(seconds.saturating_sub(1))),
        );
    }
    let minutes = seconds.div_ceil(60);
    let label = match (minutes / 60, minutes % 60) {
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}m"),
    };
    // The next minute down, or the switch to "59:59" below an hour.
    let changes_at = ((minutes - 1) * 60).max(3599);
    (label, wait.saturating_sub(Duration::from_secs(changes_at)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resend_countdown_shows_minutes_and_seconds_rounded_up() {
        assert_eq!(resend_wait(Duration::ZERO), Some(RESEND_COOLDOWN));
        assert_eq!(resend_wait(RESEND_COOLDOWN), None);
        assert_eq!(resend_wait(Duration::from_secs(90)), None);
        assert_eq!(
            resend_wait_for(Duration::from_secs(42), Duration::from_secs(10)),
            Some(Duration::from_secs(32))
        );
        assert_eq!(resend_wait_for(Duration::ZERO, Duration::ZERO), None);
        let (label, changes) = resend_countdown(RESEND_COOLDOWN);
        assert_eq!(
            (label.as_str(), changes),
            ("Resend code in 1:00", Duration::from_secs(1))
        );
        let (label, changes) = resend_countdown(Duration::from_millis(41_250));
        assert_eq!(
            (label.as_str(), changes),
            ("Resend code in 0:42", Duration::from_millis(250))
        );
        assert_eq!(
            resend_countdown(Duration::from_millis(1)).0,
            "Resend code in 0:01"
        );
    }

    #[test]
    fn waits_count_down_in_seconds_under_an_hour_then_hours_and_minutes() {
        let secs = Duration::from_secs;
        assert_eq!(wait_countdown(secs(754)), ("12:34".into(), secs(1)));
        assert_eq!(
            wait_countdown(Duration::from_millis(3_599_400)),
            ("1h".into(), Duration::from_millis(400))
        );
        assert_eq!(wait_countdown(secs(3599)).0, "59:59");
        // Exactly an hour reads "1h" until it drops to "59:59" a second later.
        assert_eq!(wait_countdown(secs(3600)), ("1h".into(), secs(1)));
        assert_eq!(wait_countdown(secs(3601)), ("1h 1m".into(), secs(1)));
        assert_eq!(wait_countdown(secs(4 * 3600 + 12 * 60)).0, "4h 12m");
        // Minutes round up, so the wait shown is never shorter than the real one.
        assert_eq!(
            wait_countdown(secs(4 * 3600 + 11 * 60 + 20)),
            ("4h 12m".into(), secs(20))
        );
        assert_eq!(wait_countdown(secs(4 * 3600)).0, "4h");
        assert_eq!(wait_countdown(secs(4 * 3600 - 30)).0, "4h");
        assert_eq!(wait_countdown(secs(23 * 3600 + 59 * 60)).0, "23h 59m");
    }

    #[test]
    fn exhausted_resends_wait_for_the_server_then_offer_a_code_again() {
        let secs = Duration::from_secs;
        let cooldown = secs(4 * 3600 + 12 * 60);
        assert_eq!(limit_wait(1, cooldown, secs(10)), None);
        assert_eq!(limit_wait(0, cooldown, secs(0)), Some(cooldown));
        assert_eq!(limit_wait(0, cooldown, cooldown), None);
        assert_eq!(
            limit_hint(cooldown).0,
            "Still didn\u{2019}t get it? Check your spam folder. You can request a new code in 4h 12m."
        );
        assert_eq!(
            limit_hint(secs(754)).0,
            "Still didn\u{2019}t get it? Check your spam folder. You can request a new code in 12:34."
        );
        assert_eq!(
            too_many_codes(Some(secs(754))),
            "Too many codes requested. Try again in 12:34."
        );
        assert_eq!(
            too_many_codes(Some(secs(3 * 3600))),
            "Too many codes requested. Try again in 3h."
        );
        assert_eq!(
            too_many_codes(None),
            "Too many codes requested. Try again later."
        );
    }

    #[test]
    fn reused_challenges_keep_server_cooldown_and_remaining_count() {
        let reused = CodeChallenge {
            challenge_id: "existing".into(),
            resend_after_seconds: Some(38),
            resends_remaining: Some(2),
            reused: true,
        };
        assert_eq!(reused.resend_cooldown(), Duration::from_secs(38));
        assert_eq!(reused.next_resends_remaining(MAX_RESENDS, false), 2);
        assert_eq!(
            reused.status_notice(false, 2),
            Some(
                "We already sent a code to this email. Enter it below, or wait a moment to request a new one."
            )
        );
        let exhausted = CodeChallenge {
            challenge_id: "existing".into(),
            resend_after_seconds: Some(0),
            resends_remaining: Some(0),
            reused: true,
        };
        assert_eq!(exhausted.resend_cooldown(), Duration::ZERO);
        assert_eq!(
            exhausted.status_notice(false, 0),
            Some("We already sent a code to this email. Enter it below.")
        );
    }
}
