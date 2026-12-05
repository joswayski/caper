//! Sign-in code entry: the code alphabet and the "Resend code" cooldown,
//! shared by every desktop client's sign-in screen.

use std::time::Duration;

/// "Resend code" waits this long after each code is sent.
pub const RESEND_COOLDOWN: Duration = Duration::from_secs(60);
/// The API stops sending after three codes per 15 minutes, so a fourth would
/// never verify: one code plus at most two resends per email entry.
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

    /// Wait before "Resend code" is available again.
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
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    (
        format!("Resend code in {}:{:02}", seconds / 60, seconds % 60),
        wait.saturating_sub(Duration::from_secs(seconds.saturating_sub(1))),
    )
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
