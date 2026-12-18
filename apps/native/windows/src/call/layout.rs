//! Where a live channel's card and the people list put things, apart from
//! drawing so it tests on any OS. Lengths are DIPs; rectangles are
//! `(x, y, width, height)`.

pub type Rect = (f32, f32, f32, f32);

/// Row 1 (the channel's own row) is the card's top `ROW1_H`.
pub const ROW1_H: f32 = 32.0;
/// Row 2 (faces, who is there, Join) starts this far below the card's top.
pub const ROW2_Y: f32 = 31.0;
pub const ROW2_H: f32 = 22.0;
/// Padding under the card's last row, and the gap before the next channel.
pub const BOTTOM_PAD: f32 = 5.0;
pub const GAP: f32 = 4.0;
/// Inset of row 2 and the people list from the card's sides.
pub const INSET: f32 = 4.0;
/// A person's row in the list.
pub const PERSON_H: f32 = 26.0;
/// An open person's controls: two 24 DIP rows (two Fill bars, or a Fill bar
/// and Mute for me) with 4 above, 5 between and 6 below.
pub const CONTROL_H: f32 = 24.0;
pub const OPEN_H: f32 = 4.0 + CONTROL_H + 5.0 + CONTROL_H + 6.0;
/// Previous and Next under a long list.
pub const PAGE_H: f32 = 26.0;
/// The card's Hide under its list.
pub const HIDE_H: f32 = 20.0;
pub const HIDE_W: f32 = 40.0;
/// Faces in a stack, how far apart, and how many before \u{201c}+N\u{201d}.
pub const FACE: f32 = 18.0;
pub const FACE_STEP: f32 = 14.0;
pub const MAX_FACES: usize = 3;

/// A spot in the people list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Person(usize),
    /// Your own controls.
    Input,
    Output,
    /// Someone else's controls.
    Volume,
    LocalMute,
    Previous,
    Next,
    /// Collapses the card's list.
    Hide,
}

/// What the list shows: the rows in `range` of everyone, whose open row (if
/// any) is `open` (and whether that is you), with paging, and the card's
/// Hide at the end.
pub struct List {
    pub range: std::ops::Range<usize>,
    pub open: Option<(usize, bool)>,
    pub paged: bool,
    pub hide: bool,
}

/// The list's spots from `(x, y)`, `w` wide, and its height.
pub fn list(l: &List, x: f32, y: f32, w: f32) -> (Vec<(Slot, Rect)>, f32) {
    let mut out = Vec::new();
    let mut cy = y;
    for k in l.range.clone() {
        out.push((Slot::Person(k), (x, cy, w, PERSON_H)));
        cy += PERSON_H;
        if let Some((open, own)) = l.open
            && open == k
        {
            let (first, second) = if own {
                (Slot::Input, Slot::Output)
            } else {
                (Slot::Volume, Slot::LocalMute)
            };
            out.push((first, (x, cy + 4.0, w, CONTROL_H)));
            out.push((second, (x, cy + 4.0 + CONTROL_H + 5.0, w, CONTROL_H)));
            cy += OPEN_H;
        }
    }
    if l.paged {
        out.push((Slot::Previous, (x, cy, w / 2.0, PAGE_H)));
        out.push((Slot::Next, (x + w / 2.0, cy, w / 2.0, PAGE_H)));
        cy += PAGE_H;
    }
    if l.hide {
        out.push((Slot::Hide, (x, cy, HIDE_W.min(w), HIDE_H)));
        cy += HIDE_H;
    }
    (out, cy - y)
}

/// How far a live channel's card reaches below its top, gap included:
/// row 2 while folded, else its people list `list_h` tall.
pub fn card_pitch(list_h: Option<f32>) -> f32 {
    match list_h {
        None => ROW2_Y + ROW2_H + BOTTOM_PAD + GAP,
        Some(h) => ROW1_H + h + BOTTOM_PAD + GAP,
    }
}

/// How many faces a stack of `n` people draws, and the \u{201c}+N\u{201d} after them.
pub fn faces(n: usize) -> (usize, usize) {
    let shown = n.min(MAX_FACES);
    (shown, n - shown)
}

/// Your call's people with you first, as its card names them.
pub fn you_first<T>(mut people: Vec<T>, is_you: impl Fn(&T) -> bool) -> Vec<T> {
    if let Some(k) = people.iter().position(is_you) {
        let you = people.remove(k);
        people.insert(0, you);
    }
    people
}

/// Your call's line on its card: \u{201c}Just you\u{201d} alone, else
/// everyone's names in `names` (you already first, as \u{201c}You\u{201d}).
pub fn own_summary(names: &[&str], room_names: impl Fn(&[&str]) -> String) -> String {
    if names.len() <= 1 {
        "Just you".to_owned()
    } else {
        room_names(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folded_card_keeps_the_old_row_and_sub_row_pitch() {
        // The old row (34) and presence sub-row (28) together.
        assert_eq!(card_pitch(None), 62.0);
    }

    #[test]
    fn the_list_puts_an_open_persons_controls_under_their_row() {
        let l = List {
            range: 0..3,
            open: Some((1, false)),
            paged: false,
            hide: true,
        };
        let (spots, h) = list(&l, 10.0, 100.0, 200.0);
        let kinds: Vec<Slot> = spots.iter().map(|(s, _)| *s).collect();
        assert_eq!(
            kinds,
            [
                Slot::Person(0),
                Slot::Person(1),
                Slot::Volume,
                Slot::LocalMute,
                Slot::Person(2),
                Slot::Hide
            ]
        );
        assert_eq!(spots[2].1, (10.0, 156.0, 200.0, 24.0));
        assert_eq!(spots[3].1, (10.0, 185.0, 200.0, 24.0));
        assert_eq!(spots[4].1.1, 100.0 + 2.0 * PERSON_H + OPEN_H);
        assert_eq!(h, 3.0 * PERSON_H + OPEN_H + HIDE_H);
        assert_eq!(card_pitch(Some(h)), ROW1_H + h + BOTTOM_PAD + GAP);
    }

    #[test]
    fn your_own_row_opens_input_and_output_and_pages_split_the_width() {
        let l = List {
            range: 2..4,
            open: Some((2, true)),
            paged: true,
            hide: false,
        };
        let (spots, h) = list(&l, 0.0, 0.0, 100.0);
        assert_eq!(spots[1].0, Slot::Input);
        assert_eq!(spots[2].0, Slot::Output);
        let next = spots.iter().find(|(s, _)| *s == Slot::Next).unwrap().1;
        assert_eq!(next, (50.0, 2.0 * PERSON_H + OPEN_H, 50.0, PAGE_H));
        assert_eq!(h, 2.0 * PERSON_H + OPEN_H + PAGE_H);
    }

    #[test]
    fn an_open_person_on_another_page_shows_no_controls() {
        let l = List {
            range: 0..2,
            open: Some((5, false)),
            paged: true,
            hide: true,
        };
        let (spots, _) = list(&l, 0.0, 0.0, 100.0);
        assert!(!spots.iter().any(|(s, _)| *s == Slot::Volume));
    }

    #[test]
    fn faces_stop_at_three_then_count_the_rest() {
        assert_eq!(faces(1), (1, 0));
        assert_eq!(faces(3), (3, 0));
        assert_eq!(faces(7), (3, 4));
    }

    #[test]
    fn your_call_names_you_first_or_just_you() {
        assert_eq!(
            you_first(vec!["a", "me", "b"], |p| *p == "me"),
            ["me", "a", "b"]
        );
        assert_eq!(you_first(vec!["a", "b"], |p| *p == "me"), ["a", "b"]);
        let join = |n: &[&str]| n.join(", ");
        assert_eq!(own_summary(&["You"], join), "Just you");
        assert_eq!(own_summary(&["You", "Judy"], join), "You, Judy");
    }
}
