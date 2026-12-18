//! Voice, as on the egui desktop: who is in voice under each channel, Join
//! (or Switch) in the conversation header, the call card above the account
//! bar with the call's people, connection progress, session timer, Mute,
//! Deafen and Leave, and the account bar's microphone and deafen toggles.
//! The call itself is `caper_client::voice::Voice`. A child of `app`.

use super::{App, State, clear};
use crate::images::{Avatar, AvatarView, Icon};
use crate::ui::label;
use caper_client::calls::{self, Ring};
use caper_client::gateway::{GatewayEvent, MAX_MEDIA_CHANNELS, MediaChannel, MediaWatch};
use caper_client::model::VoiceOccupant;
use caper_client::os_notifications::Alert;
use caper_client::permissions;
use caper_client::state::{CallContext, Phase};
use caper_client::updates::Rejoin;
use caper_client::voice::{self, Preferences, Voice, VoiceOperation, VoiceSound};
use caper_client::worker::{Command, LoadError};
use gtk::{glib, prelude::*};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How often the call card redraws its session timer (speaking rings already
/// wake immediately via `Signal::Wake`).
const TICK: Duration = Duration::from_secs(1);

/// Voice rosters and availability for the open space.
#[derive(Default)]
pub(super) struct Calls {
    rosters: HashMap<String, Vec<VoiceOccupant>>,
    starts: HashMap<String, u64>,
    unavailable: HashSet<String>,
    /// `GET …/media/status` per channel.
    available: HashMap<String, bool>,
    checked: HashSet<String>,
    /// Fences roster events: advanced by every gateway connection.
    generation: u64,
    /// A join waiting for its membership check: channel, call generation
    /// and when Join was clicked.
    pending: Option<(String, u64, u64)>,
    request: u64,
    /// An incoming DM call, and the one its card shows.
    ring: Option<Ring>,
    ring_shown: Option<Instant>,
    /// An accepted call waiting for its DM to load before joining.
    answer: Option<String>,
    /// The call a restart to update left, joined again once it can be;
    /// true once its space was opened for it.
    rejoin: Option<(Rejoin, bool)>,
}

/// Where a restart to update saves the call it leaves.
const REJOIN: &str = "rejoin-call-v1";

/// Web's `voiceAction` for one channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Leave,
    Joining,
    Join { switching: bool, enabled: bool },
}

#[derive(PartialEq, Eq)]
struct VoicePersonKey {
    id: String,
    name: String,
    avatar_id: Option<i32>,
    avatar_asset: Option<String>,
    avatar_url: Option<String>,
    avatar_ready: bool,
    muted: bool,
    own: bool,
}

/// What a channel's live voice roster renders, so `render_layout` rebuilds
/// the channels list only when a visible roster or action changes.
#[derive(PartialEq, Eq)]
pub(super) struct ChannelVoiceKey {
    own: bool,
    own_pending: bool,
    own_joining: bool,
    me: String,
    started: Option<u64>,
    action: Action,
    join_tip: Option<&'static str>,
    people: Vec<VoicePersonKey>,
}

/// What a quiet channel's Join/Switch shortcut renders.
#[derive(PartialEq, Eq)]
pub(super) struct RowJoinKey {
    switching: bool,
    enabled: bool,
    tip: Option<&'static str>,
}

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

impl State {
    /// DM `id`'s call, when it can hold one (`calls::callable`).
    fn direct_target(&self, id: &str) -> Option<CallContext> {
        self.token.as_ref()?;
        let me = self.account.as_ref().map(|account| account.id.as_str());
        let direct = self.directs.iter().find(|direct| direct.id == id)?;
        calls::callable(direct, me, |peer| self.blocked(peer)).then(|| calls::context(direct))
    }

    fn join_unavailable(&self, channel: &str) -> Option<&'static str> {
        // Without Connect the channel's call can't be joined.
        if let Some(detail) = self.detail.as_ref().filter(|detail| !detail.space.demo)
            && detail.channels.iter().any(|item| item.id == channel)
            && !detail.can_in(channel, self.me(), permissions::CONNECT)
        {
            return Some(permissions::CONNECT_DENIED);
        }
        match self.calls.available.get(channel) {
            Some(true) => None,
            Some(false) => Some("Joining is not available at this time."),
            None => Some("Checking voice availability…"),
        }
    }

    fn voice_target(&self, channel: &str) -> Option<(CallContext, Option<String>)> {
        let detail = self.detail.as_ref()?;
        let target = detail.channels.iter().find(|item| item.id == channel)?;
        if !target.joined
            || self.calls.unavailable.contains(channel)
            || (!detail.space.demo && self.token.is_none())
            || self.join_unavailable(channel).is_some()
        {
            return None;
        }
        Some((
            CallContext {
                channel_id: target.id.clone(),
                channel_name: target.name.clone(),
                space_name: detail.space.name.clone(),
            },
            (!detail.space.demo).then(|| detail.space.id.clone()),
        ))
    }
}

impl App {
    /// The saved device choices and volumes, applied before any call.
    pub(super) fn restore_voice(&self) {
        if let Some(saved) = self
            .prefs
            .get::<serde_json::Value>(super::audio::PREFERENCES)
        {
            self.voice.borrow_mut().preferences = Preferences::restore(&saved.to_string());
        }
        if let Some(saved) = self.prefs.get::<String>(REJOIN) {
            self.prefs.set(REJOIN, "");
            self.state.borrow_mut().calls.rejoin =
                Rejoin::restore(&saved).map(|rejoin| (rejoin, false));
        }
    }

    /// Restart to update: the reopened Caper joins this call again.
    pub(super) fn save_rejoin(&self) {
        if let Some(rejoin) = self.voice.borrow().rejoin() {
            self.prefs.set(REJOIN, rejoin.to_json());
        }
    }

    /// After a restart to update, joins the call it left once its channel
    /// can be joined, opening the call's space first when another is open.
    fn rejoin_call(self: &Rc<Self>) {
        let idle = matches!(self.voice.borrow().state.phase, Phase::Idle);
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let Some((rejoin, opened)) = state.calls.rejoin.clone() else {
            return;
        };
        if rejoin.expired() || !idle {
            state.calls.rejoin = None;
            return;
        }
        if state.token.is_none() {
            return;
        }
        let channel = rejoin.channel;
        let joinable = match rejoin.space {
            None => state.direct_target(&channel).is_some(),
            Some(space) => match &state.detail {
                Some(detail) if detail.space.id != space => {
                    if !opened {
                        state.calls.rejoin = state.calls.rejoin.take().map(|(r, _)| (r, true));
                        let (weak, channel) = (Rc::downgrade(self), channel.clone());
                        glib::idle_add_local_once(move || {
                            let Some(app) = weak.upgrade() else { return };
                            app.navigate(&mut app.state.borrow_mut(), Some(space), Some(channel));
                            app.render();
                        });
                    }
                    false
                }
                Some(_) => state.voice_target(&channel).is_some(),
                None => false,
            },
        };
        if joinable {
            state.calls.rejoin = None;
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.join_voice(&channel);
                }
            });
        }
    }

    pub(super) fn save_voice(&self) {
        self.prefs
            .set(super::audio::PREFERENCES, &self.voice.borrow().preferences);
    }

    pub(super) fn save_voice_soon(&self) {
        self.prefs
            .set_soon(super::audio::PREFERENCES, &self.voice.borrow().preferences);
    }

    /// Reads the call's reports. An input choice they forget, because its
    /// device is gone, is forgotten in the saved preferences too.
    pub(super) fn receive_reports(&self) {
        let mut voice = self.voice.borrow_mut();
        let input = voice.preferences.input.clone();
        voice.receive();
        if let Some(sound) = voice.take_sound() {
            sound.play(voice.preferences.master_percent);
        }
        if voice.preferences.input != input {
            self.prefs
                .set(super::audio::PREFERENCES, &voice.preferences);
        }
    }

    /// Which channels' rosters a new gateway connection watches: the open
    /// space's joined channels, while the open channel or DM is joined (as
    /// desktop, so a DM keeps the sidebar's live rooms).
    pub(super) fn media_watch(&self, state: &mut State) -> MediaWatch {
        let calls = &mut state.calls;
        calls.generation += 1;
        calls.rosters.clear();
        calls.starts.clear();
        calls.unavailable.clear();
        let channels = state
            .detail
            .as_ref()
            .filter(|_| state.token.is_some() && state.joined())
            .map_or_else(Vec::new, |detail| {
                detail
                    .channels
                    .iter()
                    .filter(|channel| channel.joined)
                    .map(|channel| MediaChannel {
                        id: channel.id.clone(),
                        demo: detail.space.demo,
                    })
                    .take(MAX_MEDIA_CHANNELS)
                    .collect()
            });
        // Each joined channel's availability, once per sign-in.
        for channel in &channels {
            if state.calls.checked.insert(channel.id.clone()) {
                self.worker.send(Command::MediaStatus {
                    generation: state.epoch,
                    root: channel.id.clone(),
                    token: state.token.clone(),
                    channel: Some(channel.id.clone()),
                });
            }
        }
        // The open DM's call, when it can hold one, comes first.
        let mut channels = channels;
        if let Some(id) = state
            .direct
            .clone()
            .filter(|id| state.direct_target(id).is_some())
        {
            channels.insert(0, MediaChannel { id, demo: false });
            channels.truncate(MAX_MEDIA_CHANNELS);
        }
        MediaWatch {
            epoch: state.calls.generation,
            channels,
        }
    }

    pub(super) fn media_status(&self, state: &mut State, root: String, enabled: bool) {
        if state.calls.available.insert(root, enabled) != Some(enabled) {
            state.layout += 1;
        }
    }

    /// Roster events; anything else comes back to `gateway`.
    pub(super) fn voice_gateway(
        &self,
        state: &mut State,
        event: GatewayEvent,
    ) -> Option<GatewayEvent> {
        let calls = &mut state.calls;
        match event {
            GatewayEvent::VoiceRoster {
                generation,
                channel,
                participants,
                session_started_at,
            } if generation == calls.generation => {
                calls.unavailable.remove(&channel);
                match session_started_at.filter(|_| !participants.is_empty()) {
                    Some(started) => calls.starts.insert(channel.clone(), started),
                    None => calls.starts.remove(&channel),
                };
                calls.rosters.insert(channel, participants);
            }
            GatewayEvent::VoiceUnavailable {
                generation,
                channel,
                revoked,
            } if generation == calls.generation => {
                calls.rosters.remove(&channel);
                calls.starts.remove(&channel);
                if revoked {
                    calls.unavailable.insert(channel.clone());
                    self.voice.borrow_mut().revoke_channel(&channel);
                }
            }
            GatewayEvent::VoiceReset { generation } if generation == calls.generation => {
                calls.rosters.clear();
                calls.starts.clear();
            }
            event @ (GatewayEvent::VoiceRoster { .. }
            | GatewayEvent::VoiceUnavailable { .. }
            | GatewayEvent::VoiceReset { .. }) => {
                let _ = event;
                return None;
            }
            event => return Some(event),
        }
        state.layout += 1;
        None
    }

    fn action(&self, state: &State, id: &str) -> Action {
        let voice = self.voice.borrow();
        let own = voice.state.active_channel() == Some(id)
            && !matches!(voice.state.phase, Phase::Failed(_));
        let authorizing = state
            .calls
            .pending
            .as_ref()
            .map(|(channel, _, _)| channel.as_str());
        let connecting = matches!(
            voice.state.phase,
            Phase::Joining(_) | Phase::Reconnecting(_)
        );
        if own && matches!(voice.state.phase, Phase::Connected(_)) {
            Action::Leave
        } else if authorizing == Some(id) || own && connecting {
            Action::Joining
        } else {
            Action::Join {
                switching: !matches!(voice.state.phase, Phase::Idle | Phase::Failed(_)),
                enabled: authorizing.is_none()
                    && !connecting
                    && (state.voice_target(id).is_some() || state.direct_target(id).is_some()),
            }
        }
    }

    pub(super) fn row_join_key(&self, state: &State, id: &str) -> Option<RowJoinKey> {
        let Action::Join { switching, enabled } = self.action(state, id) else {
            return None;
        };
        let tip = state.join_unavailable(id).filter(|_| !enabled);
        Some(RowJoinKey {
            switching,
            enabled,
            tip,
        })
    }

    pub(super) fn channel_voice_key(&self, state: &State, id: &str) -> Option<ChannelVoiceKey> {
        let people = self.voice_people(state, id);
        if people.is_empty() {
            return None;
        }
        let voice = self.voice.borrow();
        let own = voice.state.active_channel() == Some(id);
        let own_pending = own
            && matches!(
                voice.state.phase,
                Phase::Joining(_) | Phase::Reconnecting(_)
            );
        let own_joining = own && matches!(voice.state.phase, Phase::Joining(_));
        let me = if own {
            voice.self_id.clone()
        } else {
            String::new()
        };
        drop(voice);
        let started = if own {
            None
        } else {
            state.calls.starts.get(id).copied()
        };
        let action = if own {
            Action::Leave
        } else {
            self.action(state, id)
        };
        let join_tip = match action {
            Action::Join { enabled: false, .. } => state.join_unavailable(id),
            _ => None,
        };
        let people = people
            .into_iter()
            .map(|person| {
                let avatar_ready = self.images.picture_ready_asset(
                    person
                        .avatar_asset
                        .as_deref()
                        .filter(|_| person.avatar_url.is_some()),
                );
                VoicePersonKey {
                    id: person.id,
                    name: person.name,
                    avatar_id: person.avatar_id,
                    avatar_asset: person.avatar_asset,
                    avatar_url: person.avatar_url,
                    avatar_ready,
                    muted: person.muted,
                    own: person.own,
                }
            })
            .collect();
        Some(ChannelVoiceKey {
            own,
            own_pending,
            own_joining,
            me,
            started,
            action,
            join_tip,
            people,
        })
    }

    /// A quiet channel row's one-click voice shortcut, as the egui desktop
    /// and web: headphones that join (or switch to) its call. None where
    /// you're already in or joining it.
    pub(super) fn row_join(
        self: &Rc<Self>,
        state: &State,
        id: &str,
        name: &str,
    ) -> Option<gtk::Button> {
        let Action::Join { switching, enabled } = self.action(state, id) else {
            return None;
        };
        let title = format!(
            "{} #{name}",
            if switching {
                "Switch voice to"
            } else {
                "Join voice in"
            }
        );
        let button: gtk::Button = crate::app::named("GtkButton", &title);
        button.set_child(Some(&self.images.icon_image(
            Icon::Headphones,
            "#b9bcbe",
            16,
        )));
        let tip = state.join_unavailable(id).filter(|_| !enabled);
        button.set_tooltip_text(Some(tip.unwrap_or(title.as_str())));
        button.set_sensitive(enabled);
        button.add_css_class("flat");
        button.add_css_class("row-action");
        button.add_css_class("row-join");
        button.set_valign(gtk::Align::Center);
        let (weak, channel) = (Rc::downgrade(self), id.to_owned());
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.join_voice(&channel);
            }
        });
        Some(button)
    }

    /// Join `channel`'s call. Space channels recheck membership first.
    pub(super) fn join_voice(self: &Rc<Self>, channel: &str) {
        {
            let mut state = self.state.borrow_mut();
            let mut voice = self.voice.borrow_mut();
            if state
                .calls
                .pending
                .as_ref()
                .is_some_and(|(_, generation, _)| *generation == voice.state.generation)
                || matches!(
                    voice.state.phase,
                    Phase::Joining(_) | Phase::Reconnecting(_)
                )
                || voice.state.active_channel() == Some(channel)
                    && !matches!(voice.state.phase, Phase::Failed(_))
            {
                return;
            }
            let clicked = now_ms();
            // A DM's call joins at once: the server checks who is in it.
            if let Some(context) = state.direct_target(channel) {
                voice.join_direct(
                    context,
                    state.token.clone().unwrap_or_default(),
                    state.name(),
                    clicked,
                    state.calls.starts.get(channel).copied(),
                );
                state.layout += 1;
                drop((state, voice));
                self.later_render();
                return;
            }
            let Some((context, space)) = state.voice_target(channel) else {
                return;
            };
            state.calls.request += 1;
            match space {
                Some(space) => {
                    state.calls.pending = Some((channel.into(), voice.state.generation, clicked));
                    self.worker.send(Command::CheckVoice {
                        request: state.calls.request,
                        voice_generation: voice.state.generation,
                        token: state.token.clone().unwrap_or_default(),
                        space,
                        channel: channel.into(),
                    });
                }
                None => voice.join(
                    context,
                    None,
                    state.token.clone(),
                    state.name(),
                    clicked,
                    state.calls.starts.get(channel).copied(),
                ),
            }
            state.layout += 1;
        }
        self.later_render();
    }

    /// The membership check answered: join, or say why not.
    pub(super) fn voice_checked(
        &self,
        state: &mut State,
        request: u64,
        voice_generation: u64,
        space: &str,
        channel: &str,
        result: Result<(), LoadError>,
    ) {
        if request != state.calls.request {
            return;
        }
        let Some((_, _, clicked)) = state.calls.pending.take() else {
            return;
        };
        state.layout += 1;
        let mut voice = self.voice.borrow_mut();
        if voice_generation != voice.state.generation {
            return;
        }
        let Some((context, target)) = state.voice_target(channel) else {
            return;
        };
        if target.as_deref() != Some(space) {
            return;
        }
        match result {
            Ok(()) => voice.join(
                context,
                target,
                state.token.clone(),
                state.name(),
                clicked,
                state.calls.starts.get(channel).copied(),
            ),
            Err(error) => {
                if error.access_denied {
                    state.calls.unavailable.insert(channel.into());
                    state.calls.rosters.remove(channel);
                    state.calls.starts.remove(channel);
                }
                voice.error = Some(error.message);
            }
        }
    }

    /// Disconnect, while in voice or still joining.
    pub(super) fn leave_voice(self: &Rc<Self>) {
        {
            let mut voice = self.voice.borrow_mut();
            voice.leave();
            voice.error = None;
            if let Some(sound) = voice.take_sound() {
                sound.play(voice.preferences.master_percent);
            }
        }
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.calls.pending = None;
            state.layout += 1;
        }
        self.later_render();
    }

    /// Connected to a voice channel, where Ctrl+Shift+M and +D apply.
    pub(super) fn in_call(&self) -> bool {
        matches!(self.voice.borrow().state.phase, Phase::Connected(_))
    }

    /// The call you're in is in the open space's channel where you lack
    /// the channel bit `flag` (a DM's call has every bit).
    fn call_denied(&self, state: &State, flag: u64) -> bool {
        let voice = self.voice.borrow();
        let Some(channel) = voice.state.active_channel() else {
            return false;
        };
        state.detail.as_ref().is_some_and(|detail| {
            !detail.space.demo
                && detail.channels.iter().any(|item| item.id == channel)
                && !detail.can_in(channel, state.me(), flag)
        })
    }

    /// Without Speak the microphone stays muted.
    fn speech_denied(&self, state: &State) -> bool {
        self.call_denied(state, permissions::SPEAK)
    }

    /// Without Share screen (STREAM) the call offers no Share screen; the
    /// API refuses it, and ends a share at its next check.
    fn stream_denied(&self, state: &State) -> bool {
        self.call_denied(state, permissions::STREAM)
    }

    /// Without Speak the call joins muted and stays so.
    pub(super) fn enforce_speak(&self, state: &State) {
        if !self.speech_denied(state) {
            return;
        }
        let mut voice = self.voice.borrow_mut();
        if !voice.state.audio.muted {
            voice.command(VoiceOperation::Mute(true));
        }
    }

    pub(super) fn toggle_mute(self: &Rc<Self>) {
        if self
            .state
            .try_borrow()
            .is_ok_and(|state| self.speech_denied(&state))
        {
            return;
        }
        {
            let mut voice = self.voice.borrow_mut();
            let muted = voice.state.audio.muted;
            voice.command(VoiceOperation::Mute(!muted));
            if let Some(sound) = voice.take_sound() {
                sound.play(voice.preferences.master_percent);
            }
        }
        self.later_render();
    }

    pub(super) fn toggle_deafen(self: &Rc<Self>) {
        {
            let mut voice = self.voice.borrow_mut();
            let deafened = voice.state.audio.deafened;
            voice.command(VoiceOperation::Deafen(!deafened));
            if let Some(sound) = voice.take_sound() {
                sound.play(voice.preferences.master_percent);
            }
        }
        self.later_render();
    }

    /// Redraw once the click being handled is over: its button may go.
    fn later_render(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(app) = weak.upgrade() {
                app.render();
            }
        });
    }

    /// Reads the call's reports.
    pub(super) fn receive_voice(self: &Rc<Self>) {
        self.receive_reports();
        self.rejoin_call();
        let voice = self.voice.borrow();
        if let Ok(mut state) = self.state.try_borrow_mut()
            && state
                .calls
                .pending
                .as_ref()
                .is_some_and(|(_, generation, _)| *generation != voice.state.generation)
        {
            state.calls.pending = None;
        }
        let busy = !matches!(voice.state.phase, Phase::Idle);
        drop(voice);
        if self.audio.borrow().is_some() {
            self.render_audio();
        }
        if busy {
            self.voice_tick();
        }
    }

    /// The rail stops showing voice in a space you just left at once, not at
    /// the next poll; a read once your leave has landed restores it if others
    /// remain.
    fn notice_left_voice(self: &Rc<Self>) {
        let in_voice = {
            let voice = self.voice.borrow();
            voice.active_space.clone().filter(|_| {
                !voice.direct && !matches!(voice.state.phase, Phase::Idle | Phase::Failed(_))
            })
        };
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let Some(left) = std::mem::replace(&mut state.voice_space_was, in_voice.clone())
            .filter(|left| in_voice.as_ref() != Some(left))
        else {
            return;
        };
        if state.voice_activity.remove(&left) {
            state.layout += 1;
        }
        drop(state);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_secs(2), move || {
            if let Some(app) = weak.upgrade() {
                app.load_voice_activity();
            }
        });
    }

    /// Redraws the call card while a call is under way.
    fn voice_tick(self: &Rc<Self>) {
        if self.voice_ticking.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            app.receive_reports();
            let minimized = app
                .ui
                .window
                .surface()
                .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
                .is_some_and(|top| top.state().contains(gtk::gdk::ToplevelState::MINIMIZED));
            if app.ui.window.is_visible() && !minimized {
                app.render_voice();
            }
            if matches!(app.voice.borrow().state.phase, Phase::Idle) {
                app.voice_ticking.set(false);
                app.render();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    /// Who is in voice in `id`: the call's own roster when it is yours.
    fn voice_people(&self, state: &State, id: &str) -> Vec<VoiceOccupant> {
        let voice = self.voice.borrow();
        if voice.state.active_channel() == Some(id)
            && !matches!(voice.state.phase, Phase::Failed(_))
        {
            let account = state.account.as_ref();
            return voice
                .participants
                .iter()
                .map(|participant| {
                    // Your own face shows the name and picture you just saved.
                    let own = account.filter(|_| participant.id == voice.self_id);
                    VoiceOccupant {
                        id: participant.id.clone(),
                        avatar_id: own.map_or(participant.avatar_id, |account| {
                            account.avatar_id.or(participant.avatar_id)
                        }),
                        avatar_asset: own.map_or_else(
                            || participant.avatar_asset.clone(),
                            |account| account.avatar_asset.clone(),
                        ),
                        avatar_url: own.map_or_else(
                            || participant.avatar_url.clone(),
                            |account| account.avatar_url.clone(),
                        ),
                        name: own
                            .and_then(|account| account.display_name.clone())
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or_else(|| participant.name.clone()),
                        muted: participant.muted,
                        deafened: participant.deafened,
                        sharing: participant.sharing(),
                        own: false,
                    }
                })
                .collect();
        }
        state.calls.rosters.get(id).cloned().unwrap_or_default()
    }

    /// The nested presence sub-row under a live channel: compact 19px avatars
    /// (with speaking rings for your own call), names/status, live timer, and
    /// Join/Switch for other rooms. Also returns how many are there and whether
    /// it's your call.
    pub(super) fn channel_voice(
        self: &Rc<Self>,
        state: &State,
        id: &str,
    ) -> Option<(gtk::Box, usize, bool)> {
        let people = self.voice_people(state, id);
        if people.is_empty() {
            return None;
        }
        let own = self.voice.borrow().state.active_channel() == Some(id);
        let own_pending = own
            && matches!(
                self.voice.borrow().state.phase,
                Phase::Joining(_) | Phase::Reconnecting(_)
            );
        let own_joining = own && matches!(self.voice.borrow().state.phase, Phase::Joining(_));
        let list = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        list.add_css_class("voice-roster");
        if own {
            list.add_css_class("own");
            if own_pending {
                list.add_css_class("pending");
            }
        }
        let started = if own {
            None
        } else {
            state.calls.starts.get(id).copied()
        };
        let name = state
            .detail
            .as_ref()
            .and_then(|detail| detail.channels.iter().find(|channel| channel.id == id))
            .map_or_else(String::new, |channel| channel.name.clone());

        // Up to three overlapping 19px faces, with speaking rings in your call.
        let shown = people.len().min(3);
        let faces = gtk::Fixed::new();
        faces.add_css_class("room-faces");
        let me = self.voice.borrow().self_id.clone();
        {
            let voice = self.voice.borrow();
            let now = Instant::now();
            for (index, person) in people.iter().take(shown).enumerate() {
                let avatar = AvatarView::new(19, false);
                avatar.set(
                    &self.images,
                    &Avatar::new(
                        &person.name,
                        person.avatar_id,
                        &person.avatar_asset,
                        &person.avatar_url,
                    ),
                );
                if own {
                    if voice.speaking(&person.id, person.muted, now) {
                        avatar.root.add_css_class("speaking");
                    }
                    self.speaking_rings.borrow_mut().push((
                        avatar.root.clone().upcast(),
                        person.id.clone(),
                        person.muted,
                    ));
                }
                // In your call, someone else's face opens their audio, as
                // the drawer's person buttons do, and yours your own.
                if own {
                    let mine = person.id == me;
                    let (name, tooltip) = if mine {
                        ("Your audio".to_owned(), "Your audio settings")
                    } else {
                        (format!("{} audio", person.name), "User volume")
                    };
                    let button: gtk::Button = crate::app::named("GtkButton", &name);
                    button.add_css_class("flat");
                    button.add_css_class("room-face");
                    button.set_child(Some(&avatar.root));
                    button.set_tooltip_text(Some(tooltip));
                    let (weak, id) = (Rc::downgrade(self), person.id.clone());
                    button.connect_clicked(move |button| {
                        if let Some(app) = weak.upgrade() {
                            if mine {
                                app.self_audio(button.upcast_ref());
                            } else {
                                app.participant_audio(&id, button.upcast_ref());
                            }
                        }
                    });
                    faces.put(&button, index as f64 * 14.0, 0.0);
                } else {
                    faces.put(&avatar.root, index as f64 * 14.0, 0.0);
                }
            }
        }
        faces.set_size_request(19 + (shown.saturating_sub(1) as i32) * 14, 19);
        faces.set_valign(gtk::Align::Center);
        list.append(&faces);
        if people.len() > 3 {
            let more = label(&format!("+{}", people.len() - 3), &["room-more"]);
            more.set_valign(gtk::Align::Center);
            list.append(&more);
        }

        let timer = started.map(|started| {
            let clock = label(
                &voice::session_duration(started, now_ms()),
                &["small", "voice-timer"],
            );
            clock.set_valign(gtk::Align::Center);
            self.room_timers.borrow_mut().push((clock.clone(), started));
            self.room_tick();
            clock
        });

        if own {
            // Anywhere else on the row, or a right click, opens the first
            // other person's audio, or alone your own. On release, as
            // buttons and the list's row activation: a face button claims
            // its own click first, and claiming here keeps the channel row
            // from activating too.
            let first = people
                .iter()
                .find(|person| person.id != me)
                .map(|person| person.id.clone());
            let click = gtk::GestureClick::new();
            click.set_button(0);
            let (weak, anchor) = (Rc::downgrade(self), list.clone());
            click.connect_released(move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(app) = weak.upgrade() {
                    match &first {
                        Some(id) => app.participant_audio(id, anchor.upcast_ref()),
                        None => app.self_audio(anchor.upcast_ref()),
                    }
                }
            });
            list.add_controller(click);
            let label_text = if people.len() <= 1 {
                if own_joining {
                    "Connecting…".to_owned()
                } else {
                    "In voice".to_owned()
                }
            } else {
                let mut names = Vec::with_capacity(people.len());
                if people.iter().any(|person| person.id == me) {
                    names.push("You");
                }
                for person in &people {
                    if person.id != me {
                        names.push(person.name.as_str());
                    }
                }
                voice::room_names(&names)
            };
            let info = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            info.set_hexpand(true);
            info.set_valign(gtk::Align::Center);
            let names_label = label(&label_text, &["small", "room-names"]);
            names_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            names_label.set_xalign(0.0);
            info.append(&names_label);
            list.append(&info);
            return Some((list, people.len(), own));
        }

        let action = self.action(state, id);
        // Your account in this call on another device: said instead of names.
        let names_label = label(
            &voice::room_line(&people, action == Action::Joining),
            &["small", "muted", "room-names"],
        );
        names_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        names_label.set_hexpand(true);
        names_label.set_xalign(0.0);
        names_label.set_valign(gtk::Align::Center);
        list.append(&names_label);
        if let Some(clock) = timer {
            list.append(&clock);
        }
        let action = match action {
            Action::Join { switching, enabled } => {
                let button: gtk::Button = crate::app::named(
                    "GtkButton",
                    &format!("{} #{name}", if switching { "Switch to" } else { "Join" }),
                );
                crate::app::show_text(&button, if switching { "Switch" } else { "Join" });
                button.set_sensitive(enabled);
                button.set_tooltip_text(Some(
                    &state.join_unavailable(id).filter(|_| !enabled).map_or_else(
                        || {
                            format!(
                                "{} #{name}",
                                if switching {
                                    "Switch voice to"
                                } else {
                                    "Join voice in"
                                }
                            )
                        },
                        str::to_owned,
                    ),
                ));
                if !switching {
                    button.add_css_class("primary");
                }
                let (weak, channel) = (Rc::downgrade(self), id.to_owned());
                button.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.join_voice(&channel);
                    }
                });
                Some(button)
            }
            Action::Joining => {
                let button = gtk::Button::with_label("Joining…");
                button.set_sensitive(false);
                button.set_tooltip_text(Some(&format!("Connecting to #{name}…")));
                Some(button)
            }
            Action::Leave => None,
        };
        if let Some(button) = action {
            button.add_css_class("room-action");
            button.set_valign(gtk::Align::Center);
            list.append(&button);
        }
        Some((list, people.len(), own))
    }

    /// Whether the window is on screen: shown and not minimized.
    pub(super) fn window_shown(&self) -> bool {
        let minimized = self
            .ui
            .window
            .surface()
            .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
            .is_some_and(|top| top.state().contains(gtk::gdk::ToplevelState::MINIMIZED));
        self.ui.window.is_visible() && !minimized
    }

    /// Restarts the sidebar's room timers, parked while the window was
    /// hidden or minimized, showing the current time at once, and builds
    /// the member list and refreshes stale message link cards, which wait
    /// off screen too.
    fn room_resume(self: &Rc<Self>) {
        if !self.window_shown() {
            return;
        }
        self.screens_resume();
        self.render_members();
        self.request_link_cards();
        if self.room_ticking.get() {
            return;
        }
        {
            let mut timers = self.room_timers.borrow_mut();
            timers.retain(|(label, _)| label.parent().is_some());
            if timers.is_empty() {
                return;
            }
            let now = now_ms();
            for (label, started) in timers.iter() {
                label.set_label(&voice::session_duration(*started, now));
            }
        }
        self.room_tick();
    }

    /// Keeps the sidebar's room timers running while any show and the
    /// window is on screen (`room_resume` restarts them).
    fn room_tick(self: &Rc<Self>) {
        if !self.window_shown() || self.room_ticking.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !app.window_shown() {
                app.room_ticking.set(false);
                return glib::ControlFlow::Break;
            }
            let mut timers = app.room_timers.borrow_mut();
            timers.retain(|(label, _)| label.parent().is_some());
            if timers.is_empty() {
                app.room_ticking.set(false);
                return glib::ControlFlow::Break;
            }
            let minimized = app
                .ui
                .window
                .surface()
                .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
                .is_some_and(|top| top.state().contains(gtk::gdk::ToplevelState::MINIMIZED));
            if app.ui.window.is_visible() && !minimized {
                let now = now_ms();
                for (label, started) in timers.iter() {
                    label.set_label(&voice::session_duration(*started, now));
                }
            }
            glib::ControlFlow::Continue
        });
    }

    fn occupant(&self, person: &VoiceOccupant, own: bool, size: i32) -> gtk::Box {
        let voice = self.voice.borrow();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("voice-person");
        let avatar = AvatarView::new(size, false);
        avatar.set(
            &self.images,
            &Avatar::new(
                &person.name,
                person.avatar_id,
                &person.avatar_asset,
                &person.avatar_url,
            ),
        );
        if own {
            if voice.speaking(&person.id, person.muted, Instant::now()) {
                avatar.root.add_css_class("speaking");
            }
            self.speaking_rings.borrow_mut().push((
                avatar.root.clone().upcast(),
                person.id.clone(),
                person.muted,
            ));
        }
        row.append(&avatar.root);
        let name = label(&person.name, &["small"]);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_hexpand(true);
        row.append(&name);
        if person.sharing {
            let live = label("Live", &["participant-live"]);
            live.set_tooltip_text(Some("Sharing their screen"));
            live.set_valign(gtk::Align::Center);
            row.append(&live);
        }
        if person.deafened {
            let icon = self.images.icon_image(Icon::HeadphoneOff, "#e5735a", 13);
            icon.set_tooltip_text(Some("Deafened"));
            row.append(&icon);
        } else if person.muted {
            let icon = self.images.icon_image(Icon::MicOff, "#e5735a", 13);
            icon.set_tooltip_text(Some("Muted"));
            row.append(&icon);
        }
        row
    }

    /// The header's Join, Switch, Joining… or Leave voice, the call card and
    /// the account bar's toggles.
    pub(super) fn render_voice(self: &Rc<Self>) {
        self.render_ring();
        self.notice_left_voice();
        let Ok(state) = self.state.try_borrow() else {
            return;
        };
        let ui = &self.ui;
        let minimized = ui
            .window
            .surface()
            .and_then(|surface| surface.downcast::<gtk::gdk::Toplevel>().ok())
            .is_some_and(|toplevel| {
                toplevel
                    .state()
                    .contains(gtk::gdk::ToplevelState::MINIMIZED)
            });
        if !ui.window.is_visible() || minimized {
            self.enforce_speak(&state);
            drop(state);
            let now = Instant::now();
            let mut voice = self.voice.borrow_mut();
            if let Some(sound) = voice.poll_ring_sound(now) {
                let volume = if sound == VoiceSound::Ring {
                    voice.preferences.master_percent * 3 / 4
                } else {
                    voice.preferences.master_percent
                };
                sound.play(volume);
            }
            return;
        }
        self.render_direct_call(&state);
        let channel = state
            .channel
            .clone()
            .filter(|_| state.direct.is_none() && state.joined() && state.detail.is_some());
        match channel.as_deref() {
            Some(id) if state.token.is_some() => {
                let action = self.action(&state, id);
                let (text, enabled, tooltip) = match action {
                    Action::Leave => ("Leave voice", true, "Leave voice".to_owned()),
                    Action::Joining => (
                        "Joining…",
                        false,
                        format!("Connecting to #{}…", state.channel_name),
                    ),
                    Action::Join { switching, enabled } => (
                        if switching { "Switch" } else { "Join" },
                        enabled,
                        state
                            .join_unavailable(id)
                            .map(str::to_owned)
                            .filter(|_| !enabled)
                            .unwrap_or_else(|| {
                                format!(
                                    "{} #{}",
                                    if switching {
                                        "Switch voice to"
                                    } else {
                                        "Join voice in"
                                    },
                                    state.channel_name
                                )
                            }),
                    ),
                };
                // Named with its channel, as the call card's Join: "Join
                // voice in #general".
                let name = match action {
                    Action::Join { switching, .. } => format!(
                        "{} #{}",
                        if switching {
                            "Switch voice to"
                        } else {
                            "Join voice in"
                        },
                        state.channel_name
                    ),
                    _ => text.to_owned(),
                };
                if ui.voice_join.widget_name() != name.as_str() {
                    crate::app::show_text(&ui.voice_join, text);
                    ui.voice_join.set_widget_name(&name);
                    crate::app::rename(ui.voice_join.upcast_ref(), &name);
                }
                if ui.voice_join.is_sensitive() != enabled {
                    ui.voice_join.set_sensitive(enabled);
                }
                if ui.voice_join.tooltip_text().as_deref() != Some(tooltip.as_str()) {
                    ui.voice_join.set_tooltip_text(Some(&tooltip));
                }
                // Leave lives on the call card; Switch is neutral. As on
                // desktop, a wide window's voice lives in the sidebar's
                // channel rows; only a narrow one offers it here.
                let show_join = action != Action::Leave && self.narrow.get();
                if ui.voice_join.is_visible() != show_join {
                    ui.voice_join.set_visible(show_join);
                }
                let primary = matches!(
                    action,
                    Action::Join {
                        switching: false,
                        ..
                    }
                );
                if primary != ui.voice_join.has_css_class("primary") {
                    if primary {
                        ui.voice_join.add_css_class("primary");
                    } else {
                        ui.voice_join.remove_css_class("primary");
                    }
                }
            }
            _ => {
                if ui.voice_join.is_visible() {
                    ui.voice_join.set_visible(false);
                }
            }
        }
        self.enforce_speak(&state);
        let speech_denied = self.speech_denied(&state);
        let stream_denied = self.stream_denied(&state);
        if ui.mic.is_sensitive() != !speech_denied {
            ui.mic.set_sensitive(!speech_denied);
        }
        let voice = self.voice.borrow();
        let audio = voice.state.audio;
        let mic_tooltip = if speech_denied {
            permissions::SPEAK_DENIED
        } else if audio.muted {
            "Unmute"
        } else {
            "Mute"
        };
        if ui.mic.tooltip_text().as_deref() != Some(mic_tooltip) {
            ui.mic.set_tooltip_text(Some(mic_tooltip));
        }
        let toggles = (audio.muted, audio.deafened);
        let previous = self.rendered_toggles.replace(Some(toggles));
        if previous != Some(toggles) {
            // A muted microphone or deafened output turns its button and
            // chevron red over a red wash, as on web, macOS and Discord.
            let tint = |off: bool| if off { "#ff6e7f" } else { "#b9bcbe" };
            for (button, chevron, off) in [
                (&ui.mic, &ui.input_options, audio.muted),
                (&ui.deafen, &ui.output_options, audio.deafened),
            ] {
                for b in [button, chevron] {
                    if off != b.has_css_class("voice-off") {
                        if off {
                            b.add_css_class("voice-off");
                        } else {
                            b.remove_css_class("voice-off");
                        }
                    }
                }
                let image = self.images.icon_image(Icon::ChevronDown, tint(off), 12);
                image.set_halign(gtk::Align::Center);
                image.set_valign(gtk::Align::Center);
                chevron.set_child(Some(&image));
            }
            // The icon that changed squashes as it lands (style.css's
            // `.squash`), as Discord's.
            let landed = |image: gtk::Image, changed: bool| {
                if changed {
                    image.add_css_class("squash");
                }
                image
            };
            ui.mic.set_child(Some(&landed(
                self.images.icon_image(
                    if audio.muted { Icon::MicOff } else { Icon::Mic },
                    tint(audio.muted),
                    18,
                ),
                previous.is_some_and(|(muted, _)| muted != audio.muted),
            )));
            ui.deafen.set_child(Some(&landed(
                self.images.icon_image(
                    if audio.deafened {
                        Icon::VolumeOff
                    } else {
                        Icon::Headphones
                    },
                    tint(audio.deafened),
                    18,
                ),
                previous.is_some_and(|(_, deafened)| deafened != audio.deafened),
            )));
            let deafen_tip = if audio.deafened { "Undeafen" } else { "Deafen" };
            if ui.deafen.tooltip_text().as_deref() != Some(deafen_tip) {
                ui.deafen.set_tooltip_text(Some(deafen_tip));
            }
        }

        // The call card redraws when what it shows changes; the timer ticks.
        let now = Instant::now();
        let context = match &voice.state.phase {
            Phase::Idle => None,
            Phase::Joining(context)
            | Phase::Connected(context)
            | Phase::Reconnecting(context)
            | Phase::Failed(context) => Some(context.clone()),
        };
        let timer = voice
            .session_started_at
            .filter(|_| matches!(voice.state.phase, Phase::Connected(_)))
            .map(|started| voice::session_duration(started, now_ms()));
        let error = voice.error.clone();
        let people = context
            .as_ref()
            .map(|context| self.voice_people(&state, &context.channel_id))
            .unwrap_or_default();
        // Show `context.space_name` as a muted subtitle only when viewing a
        // different space or browsing DMs (never when already viewing that space).
        let show_space = context.as_ref().is_some_and(|context| {
            !context.space_name.is_empty()
                && if voice.direct {
                    state.direct.as_deref() != Some(context.channel_id.as_str())
                } else {
                    state.direct.is_some()
                        || state
                            .detail
                            .as_ref()
                            .map(|detail| detail.space.name.as_str())
                            != Some(context.space_name.as_str())
                }
        });
        let key = format!(
            "{:?}|{:?}|{:?}|{}|{:?}|{}|{}|{}|{}|{}",
            voice.state.phase,
            error,
            toggles,
            voice.microphone_lost,
            voice.ring_status(now),
            voice.can_share() && !stream_denied,
            voice.share.is_some(),
            voice.shares_full(),
            show_space,
            people
                .iter()
                .map(|person| format!(
                    "{}:{}:{}:{:?}:{:?}:{}:{}",
                    person.id,
                    person.muted,
                    person.deafened,
                    person.avatar_id,
                    person.avatar_asset,
                    person.name,
                    person.sharing
                ))
                .collect::<Vec<_>>()
                .join(",")
        );
        // Speaking flips several times a second: toggle the rings already
        // shown instead of rebuilding the card and the sidebar's roster.
        self.speaking_rings
            .borrow_mut()
            .retain(|(avatar, id, muted)| {
                if avatar.root().is_none() {
                    return false;
                }
                let speaking = voice.speaking(id, *muted, now);
                if speaking != avatar.has_css_class("speaking") {
                    if speaking {
                        avatar.add_css_class("speaking");
                    } else {
                        avatar.remove_css_class("speaking");
                    }
                }
                true
            });
        // Light the bottom dock's own avatar ring when you speak in a call.
        let self_speaking = matches!(voice.state.phase, Phase::Connected(_))
            && !voice.self_id.is_empty()
            && voice.speaking(&voice.self_id, audio.muted, now);
        if self_speaking != ui.account_avatar.root.has_css_class("speaking") {
            if self_speaking {
                ui.account_avatar.root.add_css_class("speaking");
            } else {
                ui.account_avatar.root.remove_css_class("speaking");
            }
        }
        drop(voice);
        drop(state);
        {
            let mut voice = self.voice.borrow_mut();
            if let Some(sound) = voice.poll_ring_sound(now) {
                let volume = if sound == VoiceSound::Ring {
                    voice.preferences.master_percent * 3 / 4
                } else {
                    voice.preferences.master_percent
                };
                sound.play(volume);
            }
        }
        if let Some(label) = self.voice_timer.borrow().as_ref() {
            let next_timer = timer.as_deref().unwrap_or_default();
            if label.label().as_str() != next_timer {
                label.set_label(next_timer);
            }
        }
        self.render_screens();
        if *self.rendered_card.borrow() == key {
            return;
        }
        *self.rendered_card.borrow_mut() = key;
        // The sidebar's roster shows the same people.
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.layout += 1;
        }
        self.build_call_card(context, error, timer, &people, !stream_denied, show_space);
    }

    fn build_call_card(
        self: &Rc<Self>,
        context: Option<CallContext>,
        error: Option<String>,
        timer: Option<String>,
        people: &[VoiceOccupant],
        stream: bool,
        show_space: bool,
    ) {
        let card = &self.ui.call_card;
        let panel = &self.ui.account_panel;
        clear(card);
        *self.voice_timer.borrow_mut() = None;
        let set_panel_state = |connected: bool, pending: bool, failed: bool| {
            for (class, on) in [
                ("voice-connected", connected),
                ("voice-pending", pending),
                ("voice-failed", failed),
            ] {
                if on {
                    panel.add_css_class(class);
                } else {
                    panel.remove_css_class(class);
                }
            }
        };
        let phase = self.voice.borrow().state.phase.clone();
        let Some(context) = context else {
            card.remove_css_class("pending");
            // An error from a join that never started (a failed check).
            if let Some(error) = error {
                card.add_css_class("failed");
                set_panel_state(false, false, true);
                let upper = gtk::Box::new(gtk::Orientation::Vertical, 6);
                upper.add_css_class("call-upper");
                let text = label(&error, &["error", "small"]);
                text.set_wrap(true);
                text.set_xalign(0.0);
                upper.append(&text);
                let dismiss = gtk::Button::with_label("Dismiss");
                dismiss.set_halign(gtk::Align::Start);
                let weak = Rc::downgrade(self);
                dismiss.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.voice.borrow_mut().error = None;
                        app.later_render();
                    }
                });
                upper.append(&dismiss);
                card.append(&upper);
                card.set_visible(true);
            } else {
                card.remove_css_class("failed");
                set_panel_state(false, false, false);
                card.set_visible(false);
            }
            return;
        };
        card.set_visible(true);
        let failed = matches!(phase, Phase::Failed(_));
        let joining = matches!(phase, Phase::Joining(_));
        let pending = matches!(phase, Phase::Joining(_) | Phase::Reconnecting(_));
        if pending {
            card.add_css_class("pending");
        } else {
            card.remove_css_class("pending");
        }
        if failed {
            card.add_css_class("failed");
        } else {
            card.remove_css_class("failed");
        }
        set_panel_state(!failed && !pending, pending, failed);

        let upper = gtk::Box::new(gtk::Orientation::Vertical, 6);
        upper.add_css_class("call-upper");

        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.add_css_class("call-header");

        let meta = gtk::Box::new(gtk::Orientation::Vertical, 2);
        meta.set_hexpand(true);
        meta.set_valign(gtk::Align::Center);

        let direct = self.voice.borrow().direct;
        let name = gtk::Button::with_label(&Voice::call_title(&context, direct));
        if let Some(child) = name.child().and_downcast::<gtk::Label>() {
            child.set_ellipsize(gtk::pango::EllipsizeMode::End);
            child.set_xalign(0.0);
        }
        name.add_css_class("flat");
        name.add_css_class("call-channel");
        name.set_halign(gtk::Align::Start);
        name.set_valign(gtk::Align::Center);
        name.set_tooltip_text(Some("Open the call's chat"));
        let weak = Rc::downgrade(self);
        let (channel, space) = (
            context.channel_id.clone(),
            self.voice.borrow().active_space.clone(),
        );
        name.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if direct {
                app.open_direct(channel.clone());
                return;
            }
            {
                let mut state = app.state.borrow_mut();
                if state.channel.as_deref() == Some(&channel) && state.direct.is_none() {
                    return;
                }
                let space = space.clone().or_else(|| state.space.clone());
                app.navigate(&mut state, space, Some(channel.clone()));
            }
            app.later_render();
        });
        meta.append(&name);

        let status_text = match phase {
            Phase::Joining(_) => "Connecting…",
            Phase::Reconnecting(_) => "Reconnecting…",
            Phase::Failed(_) => "Disconnected",
            // Connected, but muted because its input went away.
            Phase::Connected(_) if self.voice.borrow().microphone_lost => {
                voice::MICROPHONE_DISCONNECTED
            }
            // Your DM call: "Calling…", then "No answer".
            Phase::Connected(_) => self
                .voice
                .borrow()
                .ring_status(Instant::now())
                .unwrap_or_default(),
            _ => "",
        };
        let quiet_status = status_text == voice::NO_ANSWER;
        let live_status = status_text == voice::CALLING;

        let meta_line = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        meta_line.set_valign(gtk::Align::Center);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("call-dot");
        if failed {
            dot.add_css_class("failed");
        } else if quiet_status {
            dot.add_css_class("quiet");
        } else if pending {
            dot.add_css_class("pending");
        }
        dot.set_valign(gtk::Align::Center);
        meta_line.append(&dot);

        let show_clock = !joining && !failed && timer.is_some();
        if !status_text.is_empty() {
            let classes: &[&str] = if quiet_status {
                &["small", "call-status", "quiet"]
            } else if live_status {
                &["small", "call-status", "live"]
            } else {
                &["small", "call-status"]
            };
            let status = label(status_text, classes);
            status.set_xalign(0.0);
            status.set_ellipsize(gtk::pango::EllipsizeMode::End);
            meta_line.append(&status);
        } else if !show_clock {
            let live_label = label("In voice", &["small", "call-status", "live"]);
            live_label.set_xalign(0.0);
            meta_line.append(&live_label);
        }

        if show_clock {
            if !status_text.is_empty() {
                meta_line.append(&label("·", &["small", "muted"]));
            }
            let clock = label(
                timer.as_deref().unwrap_or_default(),
                &["small", "call-timer"],
            );
            clock.set_valign(gtk::Align::Center);
            meta_line.append(&clock);
            *self.voice_timer.borrow_mut() = Some(clock);
        } else {
            *self.voice_timer.borrow_mut() = None;
        }

        if show_space {
            meta_line.append(&label("·", &["small", "muted"]));
            let space_label = label(&context.space_name, &["small", "muted", "call-space"]);
            space_label.set_xalign(0.0);
            space_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            meta_line.append(&space_label);
        }
        meta.append(&meta_line);
        header.append(&meta);

        // Compact Share + Disconnect/Cancel live right on the header line;
        // permanent Mic & Deafen split controls live in `.dock` right below.
        if !failed {
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            actions.add_css_class("call-actions");
            actions.set_valign(gtk::Align::Center);
            if let Some(share) = self.share_button(stream) {
                actions.append(&share);
            }
            let leave: gtk::Button = crate::app::named("GtkButton", "Disconnect");
            if joining {
                leave.set_child(Some(&label("Cancel", &["small"])));
                leave.add_css_class("call-cancel");
                leave.set_tooltip_text(Some("Cancel join"));
            } else {
                let icon = self.images.icon_image(Icon::PhoneOff, "#ff6e7f", 14);
                icon.set_halign(gtk::Align::Center);
                icon.set_valign(gtk::Align::Center);
                leave.set_child(Some(&icon));
                leave.set_tooltip_text(Some("Disconnect"));
            }
            leave.add_css_class("call-leave");
            let weak = Rc::downgrade(self);
            leave.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.leave_voice();
                }
            });
            actions.append(&leave);
            header.append(&actions);
        }
        upper.append(&header);

        // Others-only participants: omit yourself so the bottom dock's profile
        // is never duplicated, leaving a slim 1-row drawer when alone.
        if !joining && !failed {
            let me = self.voice.borrow().self_id.clone();
            let others: Vec<&VoiceOccupant> =
                people.iter().filter(|person| person.id != me).collect();
            if !others.is_empty() {
                let roster = gtk::Box::new(gtk::Orientation::Vertical, 2);
                roster.add_css_class("call-others");
                for person in others {
                    let row = self.occupant(person, true, 20);
                    // Others' audio controls: what you hear from them.
                    let button: gtk::Button =
                        crate::app::named("GtkButton", &format!("{} audio", person.name));
                    button.add_css_class("flat");
                    button.add_css_class("voice-person-button");
                    button.set_child(Some(&row));
                    button.set_tooltip_text(Some("User volume"));
                    let (weak, id) = (Rc::downgrade(self), person.id.clone());
                    button.connect_clicked(move |button| {
                        if let Some(app) = weak.upgrade() {
                            app.participant_audio(&id, button.upcast_ref());
                        }
                    });
                    roster.append(&button);
                }
                upper.append(&roster);
            }
        }
        if let Some(error) = error {
            let text = label(&error, &["error", "small"]);
            text.set_wrap(true);
            text.set_xalign(0.0);
            upper.append(&text);
        }
        card.append(&upper);

        if failed {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            buttons.add_css_class("call-deck");
            let again = gtk::Button::with_label("Try again");
            again.add_css_class("primary");
            again.set_hexpand(true);
            let weak = Rc::downgrade(self);
            let channel = context.channel_id.clone();
            again.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.voice.borrow_mut().error = None;
                    app.join_voice(&channel);
                }
            });
            buttons.append(&again);
            let dismiss: gtk::Button = crate::app::named("GtkButton", "Dismiss");
            dismiss.set_child(Some(&label("Dismiss", &["strong"])));
            dismiss.add_css_class("flat");
            let weak = Rc::downgrade(self);
            dismiss.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.leave_voice();
                }
            });
            buttons.append(&dismiss);
            card.append(&buttons);
        }
    }

    /// A participant's volume and Mute for me, as the desktop's call list.
    fn participant_audio(self: &Rc<Self>, id: &str, anchor: &gtk::Widget) {
        let playback = self.voice.borrow().playback(id);
        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        body.set_margin_start(6);
        body.set_margin_end(6);
        body.set_margin_top(6);
        body.set_margin_bottom(6);
        body.set_size_request(220, -1);
        body.append(&label("User volume", &["small", "strong"]));
        let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 200.0, 1.0);
        volume.set_digits(0);
        volume.set_draw_value(true);
        volume.set_value_pos(gtk::PositionType::Right);
        volume.set_value(f64::from(playback.gain_percent));
        body.append(&volume);
        let mute = crate::app::named::<gtk::CheckButton>("GtkCheckButton", "Mute for me");
        mute.set_label(Some("Mute for me"));
        mute.set_active(playback.muted);
        body.append(&mute);
        body.append(&label("Only changes what you hear.", &["muted", "small"]));
        popover.set_child(Some(&body));
        let apply = {
            let (weak, id) = (Rc::downgrade(self), id.to_owned());
            let (volume, mute) = (volume.clone(), mute.clone());
            move || {
                if let Some(app) = weak.upgrade() {
                    let mut playback = app.voice.borrow().playback(&id);
                    playback.gain_percent = volume.value().round() as u16;
                    playback.muted = mute.is_active();
                    app.voice
                        .borrow_mut()
                        .set_participant_playback(&id, playback);
                }
            }
        };
        let on_volume = apply.clone();
        volume.connect_value_changed(move |_| on_volume());
        mute.connect_toggled(move |_| apply());
        super::popup(&popover, anchor);
    }

    /// Your own Input and Output volume, as the account bar's menus set
    /// them, from your face in your call's sidebar row.
    fn self_audio(self: &Rc<Self>, anchor: &gtk::Widget) {
        // A dialog, as a popover's generic role can't carry a name.
        let popover = gtk::Popover::builder()
            .accessible_role(gtk::AccessibleRole::Dialog)
            .build();
        crate::app::rename(popover.upcast_ref(), "Your audio settings");
        popover.add_css_class("menu");
        let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        body.set_margin_start(6);
        body.set_margin_end(6);
        body.set_margin_top(6);
        body.set_margin_bottom(6);
        body.set_size_request(220, -1);
        for (input, title) in [(true, "Input volume"), (false, "Output volume")] {
            body.append(&label(title, &["small", "strong"]));
            body.append(&self.own_volume(input));
        }
        popover.set_child(Some(&body));
        super::popup(&popover, anchor);
    }

    /// A live `voice.started` for one of your DMs: it rings, unless you
    /// are already in that call.
    pub(super) fn incoming_call(&self, state: &mut State, alert: &Alert) {
        let Some(ring) = Ring::from_alert(alert, Instant::now()) else {
            return;
        };
        if ring.wanted(self.voice.borrow().state.active_channel()) {
            state.calls.ring = Some(ring);
            state.layout += 1;
        }
    }

    /// The DM header's Call: a phone that calls, "2 in call · Join" while
    /// others are in it, or Joining…; hidden in your call (its card has
    /// the controls) and where the DM can't hold one.
    fn render_direct_call(self: &Rc<Self>, state: &State) {
        let button = &self.ui.direct_call;
        let Some((id, context)) = state
            .direct
            .as_deref()
            .and_then(|id| Some((id, state.direct_target(id)?)))
        else {
            button.set_visible(false);
            return;
        };
        let action = self.action(state, id);
        let others = state.calls.rosters.get(id).map_or(0, Vec::len);
        let (key, text, enabled, tip) = match action {
            Action::Leave => {
                button.set_visible(false);
                return;
            }
            Action::Joining => (
                "Joining…".to_owned(),
                Some("Joining…".to_owned()),
                false,
                format!("Connecting to {}…", context.channel_name),
            ),
            Action::Join { switching, enabled } => {
                let verb = if switching { "Switch call to" } else { "Call" };
                if others > 0 {
                    let text = format!("{} · Join", calls::in_call(others));
                    (
                        format!("Join call with {}", context.channel_name),
                        Some(text),
                        enabled,
                        format!("Join call with {}", context.channel_name),
                    )
                } else {
                    let name = format!("{verb} {}", context.channel_name);
                    (name.clone(), None, enabled, name)
                }
            }
        };
        if button.widget_name() != key.as_str() {
            match &text {
                Some(text) => crate::app::show_text(button, text),
                None => {
                    button.remove_css_class("text-button");
                    button.set_child(Some(&self.images.icon_image(Icon::Phone, "#f3f4f5", 18)));
                }
            }
            button.set_widget_name(&key);
            crate::app::rename(button.upcast_ref(), &key);
        }
        if text.is_some() && others > 0 {
            button.add_css_class("primary");
            button.remove_css_class("flat");
        } else {
            button.remove_css_class("primary");
            button.add_css_class("flat");
        }
        button.set_sensitive(enabled);
        button.set_tooltip_text(Some(&tip));
        button.set_visible(true);
    }

    /// The incoming call card over the window: who is calling, Accept and
    /// Decline. It goes after `calls::RING_FOR`, once you are in that call,
    /// or when the DM's call is seen empty.
    fn render_ring(self: &Rc<Self>) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        // An accepted call joins once its DM is known.
        if let Some(id) = state
            .calls
            .answer
            .clone()
            .filter(|id| state.direct_target(id).is_some())
        {
            state.calls.answer = None;
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.join_voice(&id);
                }
            });
        }
        let now = Instant::now();
        let active = self
            .voice
            .borrow()
            .state
            .active_channel()
            .map(str::to_owned);
        let signed_in = state.token.is_some();
        if state.calls.ring.as_ref().is_some_and(|ring| {
            !signed_in
                || ring.remaining(now).is_none()
                || !ring.wanted(active.as_deref())
                || state
                    .calls
                    .rosters
                    .get(&ring.conversation)
                    .is_some_and(Vec::is_empty)
        }) {
            state.calls.ring = None;
        }
        let card = &self.ui.incoming_call;
        let Some(ring) = state.calls.ring.clone() else {
            state.calls.ring_shown = None;
            card.set_visible(false);
            return;
        };
        if state.calls.ring_shown == Some(ring.at) {
            return;
        }
        state.calls.ring_shown = Some(ring.at);
        // The caller's picture, as the DM list has it.
        let picture = ring.caller_id.as_deref().and_then(|caller| {
            state
                .directs
                .iter()
                .flat_map(|direct| direct.people())
                .find(|person| person.id == caller)
                .map(|person| (person.avatar_asset.clone(), person.avatar_url.clone()))
        });
        drop(state);
        clear(card);
        let avatar = AvatarView::new(40, false);
        let (asset, url) = picture.unwrap_or_default();
        avatar.set(
            &self.images,
            &Avatar::new(&ring.caller, ring.avatar_id, &asset, &url),
        );
        avatar.root.set_valign(gtk::Align::Center);
        card.append(&avatar.root);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_valign(gtk::Align::Center);
        let title = label(&ring.title, &["strong"]);
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_max_width_chars(28);
        text.append(&title);
        let body = label(&ring.body, &["small", "muted"]);
        body.set_xalign(0.0);
        body.set_ellipsize(gtk::pango::EllipsizeMode::End);
        body.set_max_width_chars(28);
        text.append(&body);
        card.append(&text);
        let decline: gtk::Button = crate::app::named("GtkButton", "Decline call");
        decline.set_child(Some(&self.images.icon_image(Icon::PhoneOff, "#f3f4f5", 16)));
        decline.set_tooltip_text(Some("Decline"));
        decline.add_css_class("destructive-action");
        decline.add_css_class("call-answer");
        decline.set_valign(gtk::Align::Center);
        let weak = Rc::downgrade(self);
        decline.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.state.borrow_mut().calls.ring = None;
                app.later_render();
            }
        });
        card.append(&decline);
        let accept: gtk::Button = crate::app::named("GtkButton", "Accept call");
        accept.set_child(Some(&self.images.icon_image(Icon::Phone, "#090a0c", 16)));
        accept.set_tooltip_text(Some("Accept"));
        accept.add_css_class("primary");
        accept.add_css_class("call-answer");
        accept.set_valign(gtk::Align::Center);
        let (weak, id) = (Rc::downgrade(self), ring.conversation.clone());
        accept.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.accept_call(id.clone());
            }
        });
        card.append(&accept);
        card.set_visible(true);
        // Play the ringtone immediately and repeat it while this card stays up.
        let shown_at = ring.at;
        let master = self.voice.borrow().preferences.master_percent;
        VoiceSound::Ringtone.play(master);
        let weak_ring = Rc::downgrade(self);
        glib::timeout_add_local(calls::INCOMING_RING_INTERVAL, move || {
            let Some(app) = weak_ring.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let active = app
                .state
                .borrow()
                .calls
                .ring
                .as_ref()
                .is_some_and(|current| {
                    current.at == shown_at && current.remaining(Instant::now()).is_some()
                });
            if !active {
                return glib::ControlFlow::Break;
            }
            VoiceSound::Ringtone.play(app.voice.borrow().preferences.master_percent);
            glib::ControlFlow::Continue
        });
        // It goes on its own once it has rung long enough.
        if let Some(left) = ring.remaining(now) {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(left, move || {
                if let Some(app) = weak.upgrade() {
                    app.render();
                }
            });
        }
    }

    /// Accept: open the DM, then join its call.
    fn accept_call(self: &Rc<Self>, id: String) {
        self.ui.window.present();
        self.close_forward();
        self.close_settings();
        {
            let mut state = self.state.borrow_mut();
            state.calls.ring = None;
            if state.token.is_none() {
                return;
            }
            // A DM the list doesn't have yet joins once it loads.
            state.calls.answer = Some(id.clone());
            self.load_directs(&state);
        }
        self.open_direct(id);
        self.later_render();
    }

    /// Connects the header's voice button and the account bar's toggles.
    pub(super) fn connect_voice(self: &Rc<Self>) {
        // The sidebar's room timers resume when the window shows again.
        let weak = Rc::downgrade(self);
        self.ui.window.connect_visible_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.room_resume();
            }
        });
        let weak = Rc::downgrade(self);
        let follow = move |window: &gtk::ApplicationWindow| {
            if let Some(toplevel) = window
                .surface()
                .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
            {
                let weak = weak.clone();
                toplevel.connect_state_notify(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.room_resume();
                    }
                });
            }
        };
        if self.ui.window.is_realized() {
            follow(&self.ui.window);
        }
        self.ui.window.connect_realize(follow);
        let weak = Rc::downgrade(self);
        self.ui.direct_call.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let direct = app.state.borrow().direct.clone();
            if let Some(id) = direct {
                app.join_voice(&id);
            }
        });
        let weak = Rc::downgrade(self);
        self.ui.voice_join.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let (channel, action) = {
                let state = app.state.borrow();
                let Some(channel) = state.channel.clone() else {
                    return;
                };
                let action = app.action(&state, &channel);
                (channel, action)
            };
            match action {
                Action::Leave => app.leave_voice(),
                Action::Join { enabled: true, .. } => app.join_voice(&channel),
                _ => {}
            }
        });
        let weak = Rc::downgrade(self);
        self.ui.mic.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.toggle_mute();
            }
        });
        for (button, input) in [
            (&self.ui.input_options, true),
            (&self.ui.output_options, false),
        ] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |button| {
                if let Some(app) = weak.upgrade() {
                    app.device_menu(input, button);
                }
            });
        }
        let weak = Rc::downgrade(self);
        self.ui.deafen.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.toggle_deafen();
            }
        });
    }
}
