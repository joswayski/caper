//! The official Caper space (web's `OfficialSpace.tsx`): its "Official"
//! pill, and the one-time offer to join it after the spaces list loads.
//! Join space or Not now answers the offer on every device; closing the
//! dialog without either asks again next launch.
use crate::App;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{Dialog, Kind, Part, Rect, height, layout, width};
use caper_client::model::OfficialSpace;
use caper_client::worker::AccountOperation;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::Result;

pub const BODY: &str = "Give feedback, ask for help and see what\u{2019}s new. The Caper team is there, so if anything trips you up while you\u{2019}re getting set up, just ask.";
pub const MENTION: &str =
    "Anywhere in Caper, mention @caper (or @feedback) in a message to send it to the team.";

/// The pill: its height, and the check's size and gaps.
pub const PILL_H: f32 = 20.0;
const PILL_ICON: f32 = 13.0;
/// The offer's space icon.
const ICON: f32 = 56.0;

/// The offer's lines (`Part::Line`): its body, the @caper hint and the
/// member count.
const LINE_BODY: u8 = 0;
const LINE_MENTION: u8 = 1;
const LINE_MEMBERS: u8 = 2;

/// What the worker answered about the offer.
pub enum Answer {
    /// Show it (the server said to, and there is an official space).
    Offer(Box<OfficialSpace>),
    /// Joined `space`; `stayed` when the account already had spaces and
    /// stays where it is (otherwise `Live` opened it).
    Joined {
        space: Box<caper_client::model::Space>,
        stayed: bool,
    },
    Dismissed,
    Failed(String),
}

/// The "Official" pill's width.
pub fn pill_width(g: &Gfx) -> Result<f32> {
    let l = layout(g, "Official", &g.formats.tile_pill, 1e6)?;
    Ok(5.0 + PILL_ICON + 4.0 + width(&l) + 7.0)
}

/// Draws the "Official" pill with its top-left at (x, y): the botanical
/// accent on neutral chrome, as web's `.official-badge`.
pub fn draw_pill(g: &Gfx, dc: &ID2D1DeviceContext, x: f32, y: f32) -> Result<()> {
    let w = pill_width(g)?;
    let r = rect(x, y, x + w, y + PILL_H);
    fill_round(dc, r, PILL_H / 2.0, &g.brushes.pressed);
    stroke_round(dc, r, PILL_H / 2.0, &g.brushes.terracotta);
    let iy = y + (PILL_H - PILL_ICON) / 2.0;
    icons::draw(
        dc,
        Icon::BadgeCheck,
        rect(x + 5.0, iy, x + 5.0 + PILL_ICON, iy + PILL_ICON),
        crate::theme::terracotta_bright(),
        1.0,
    );
    let l = layout(g, "Official", &g.formats.tile_pill, 1e6)?;
    crate::text::draw(
        dc,
        &l,
        x + 5.0 + PILL_ICON + 4.0,
        y + (PILL_H - height(&l)) / 2.0,
        &g.brushes.own,
    );
    Ok(())
}

impl Dialog {
    pub fn official(offer: OfficialSpace) -> Self {
        let mut d = Self::new(Kind::Official, None, crate::composer::Composer::default());
        d.official = Some(Box::new(offer));
        d.button = Some(Part::Primary);
        d
    }

    fn official_name(&self) -> &str {
        self.official
            .as_deref()
            .and_then(|o| o.space.as_ref())
            .map_or("", |s| s.name.as_str())
    }

    pub(crate) fn official_heading(&self) -> String {
        format!("Join the official {} space?", self.official_name())
    }

    /// The heading's accessible name, with its pill.
    pub(crate) fn official_heading_label(&self) -> String {
        format!("{} Official", self.official_heading())
    }

    pub(crate) fn official_line(&self, k: u8) -> String {
        match k {
            LINE_BODY => BODY.into(),
            LINE_MENTION => MENTION.into(),
            _ => {
                let n = self.official.as_deref().map_or(0, |o| o.member_count);
                format!("{n} {}", if n == 1 { "member" } else { "members" })
            }
        }
    }

    pub(crate) fn official_primary(&self) -> &'static str {
        if self.busy && !self.declining {
            "Joining\u{2026}"
        } else {
            "Join space"
        }
    }

    pub(crate) fn official_cancel(&self) -> &'static str {
        if self.busy && self.declining {
            "Saving\u{2026}"
        } else {
            "Not now"
        }
    }

    /// The icon with the heading and pill beside it (`Part::Preview`),
    /// then the body, the @caper hint and the member count, from `y`.
    pub(crate) fn relayout_official(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        y += 12.0;
        let text_w = (inner - ICON - 14.0).max(40.0);
        let heading = layout(g, &self.official_heading(), &g.formats.direct_name, text_w)?;
        let head_h = (height(&heading) + 6.0 + PILL_H).max(ICON);
        parts.push((Part::Preview, (0.0, y, inner, head_h)));
        y += head_h;
        let mut lines = vec![LINE_BODY, LINE_MENTION];
        if self.official.as_deref().is_some_and(|o| o.member_count > 0) {
            lines.push(LINE_MEMBERS);
        }
        for k in lines {
            y += 10.0;
            let l = layout(g, &self.official_line(k), &g.formats.dialog_note, inner)?;
            parts.push((Part::Line(k), (0.0, y, inner, height(&l))));
            y += height(&l);
        }
        Ok(y)
    }

    /// The space's icon (or initial), its heading and the pill.
    pub(crate) fn draw_official_head(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let Some(space) = self.official.as_deref().and_then(|o| o.space.as_ref()) else {
            return Ok(());
        };
        let icon_y = y + (h - ICON) / 2.0;
        let r = rect(x, icon_y, x + ICON, icon_y + ICON);
        fill_round(dc, r, ICON * 0.3, &g.brushes.raised);
        stroke_round(dc, r, ICON * 0.3, &g.brushes.border);
        if !crate::avatars::draw(dc, &crate::avatars::Avatar::icon(space), r, ICON * 0.3) {
            let initial = caper_client::space_initial(&space.name);
            let l = g.layout(&gfx::wide(&initial), &g.formats.rail, ICON)?;
            crate::emoji::apply(&l, &initial, 13.0, 1.0)?;
            unsafe {
                l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                l.SetMaxHeight(ICON)?;
            }
            crate::text::draw(dc, &l, r.left, r.top, &g.brushes.muted);
        }
        let tx = x + ICON + 14.0;
        let heading = layout(
            g,
            &self.official_heading(),
            &g.formats.direct_name,
            (w - ICON - 14.0).max(40.0),
        )?;
        let block = height(&heading) + 6.0 + PILL_H;
        let ty = y + (h - block) / 2.0;
        crate::text::draw(dc, &heading, tx, ty, &g.brushes.text);
        draw_pill(g, dc, tx, ty + height(&heading) + 6.0)
    }

    /// Line `k`; "@caper" is emphasised, as web's `<strong>`.
    pub(crate) fn draw_official_line(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        k: u8,
        (x, y, w, _): Rect,
    ) -> Result<()> {
        let text = self.official_line(k);
        let l = layout(g, &text, &g.formats.dialog_note, w)?;
        if k == LINE_MENTION
            && let Some(at) = text.find("@caper")
        {
            let start = text[..at].encode_utf16().count() as u32;
            unsafe {
                let range = DWRITE_TEXT_RANGE {
                    startPosition: start,
                    length: 6,
                };
                l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range)?;
                l.SetDrawingEffect(&g.brushes.text, range)?;
            }
        }
        let brush = if k == LINE_MEMBERS {
            &g.brushes.muted
        } else {
            &g.brushes.text
        };
        crate::text::draw(dc, &l, x, y, brush);
        Ok(())
    }
}

impl App {
    /// Opens the offer once nothing else is open; it waits otherwise.
    pub fn show_official(&mut self) {
        if self.dialog.is_some() || self.live.is_none() {
            return;
        }
        if let Some(offer) = self.official.take() {
            self.open_dialog(Dialog::official(*offer));
        }
    }

    pub fn official_answer(&mut self, answer: Answer) {
        let open = self
            .dialog
            .as_ref()
            .is_some_and(|d| d.kind == Kind::Official);
        match answer {
            Answer::Offer(offer) => {
                if !open {
                    self.official = Some(offer);
                    self.show_official();
                }
            }
            Answer::Joined { space, stayed } => {
                self.official = None;
                if open {
                    self.close_dialog();
                }
                if stayed {
                    // Opening nothing rebuilds the rail, so the tile is
                    // added here, as a rename updates it in place.
                    if !self.ids.spaces.contains(&space.id) {
                        self.ids.spaces.push(space.id.clone());
                        self.c.spaces.push(crate::model::Space {
                            name: space.name.clone(),
                            icon: crate::avatars::Avatar::icon(&space),
                            official: space.official,
                        });
                    }
                    self.status = Some((
                        format!("You joined {}. Find it in your spaces.", space.name),
                        false,
                    ));
                    self.dirty.header = true;
                }
                self.dirty.rail = true;
                self.events |= crate::EV_SCREEN;
                self.need = true;
            }
            Answer::Dismissed => {
                if open {
                    self.close_dialog();
                }
            }
            Answer::Failed(e) => {
                if let Some(d) = self.dialog.as_mut().filter(|d| d.kind == Kind::Official) {
                    d.busy = false;
                    d.declining = false;
                    d.error = Some(e);
                    self.dialog_changed();
                }
            }
        }
    }

    /// Join space or Not now.
    pub(crate) fn official_activate(&mut self, part: Part) {
        let Some(d) = self.dialog.as_mut().filter(|d| d.kind == Kind::Official) else {
            return;
        };
        if d.busy {
            return;
        }
        d.busy = true;
        d.declining = part == Part::Cancel;
        d.error = None;
        if let Some(live) = &self.live {
            live.account(if part == Part::Primary {
                AccountOperation::JoinOfficialSpace
            } else {
                AccountOperation::DismissOfficialSpace
            });
        }
        self.dialog_changed();
    }
}
