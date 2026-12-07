//! Children left to right, wrapping onto another line when one is full, the
//! last child taking the rest of its line (or the next): New message's
//! pills ahead of its text, as a Mail or Discord "To:" field.
//! `gtk::FlowBox` aligns children into columns and spreads extra width
//! over all of them, so it can't do this.

use gtk::{glib, prelude::*};

/// Between children and between lines.
const GAP: i32 = 6;

glib::wrapper! {
    pub struct WrapLayout(ObjectSubclass<imp::WrapLayout>) @extends gtk::LayoutManager;
}

impl Default for WrapLayout {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// Where each child goes at `width`: (child, x, width, line), and each
/// line's height.
type Placed = (gtk::Widget, i32, i32, usize);

fn place(widget: &gtk::Widget, width: i32) -> (Vec<Placed>, Vec<i32>) {
    let mut children = Vec::new();
    let mut child = widget.first_child();
    while let Some(item) = child {
        child = item.next_sibling();
        if item.should_layout() {
            children.push(item);
        }
    }
    let count = children.len();
    let (mut placed, mut heights) = (Vec::with_capacity(count), vec![0]);
    let mut x = 0;
    for (index, child) in children.into_iter().enumerate() {
        let (min, natural, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
        let last = index + 1 == count;
        let needed = if last {
            min
        } else {
            natural.min(width).max(min)
        };
        if x > 0 && x + needed > width {
            heights.push(0);
            x = 0;
        }
        let child_width = if last {
            (width - x).max(min)
        } else {
            natural.min(width - x).max(min)
        };
        let (_, height, _, _) = child.measure(gtk::Orientation::Vertical, child_width);
        let line = heights.len() - 1;
        heights[line] = heights[line].max(height);
        placed.push((child, x, child_width, line));
        x += child_width + GAP;
    }
    (placed, heights)
}

mod imp {
    use super::{GAP, place};
    use gtk::{glib, prelude::*, subclass::prelude::*};

    #[derive(Default)]
    pub struct WrapLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for WrapLayout {
        const NAME: &'static str = "CaperWrapLayout";
        type Type = super::WrapLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for WrapLayout {}

    impl LayoutManagerImpl for WrapLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            // As wide as the widest child: the parent decides the width,
            // and lines wrap to it.
            let mut widths = (0, 0);
            let mut child = widget.first_child();
            while let Some(item) = child {
                child = item.next_sibling();
                if item.should_layout() {
                    let (min, natural, _, _) = item.measure(gtk::Orientation::Horizontal, -1);
                    widths = (widths.0.max(min), widths.1.max(natural));
                }
            }
            if orientation == gtk::Orientation::Horizontal {
                return (widths.0, widths.1, -1, -1);
            }
            let width = if for_size < 0 { widths.1 } else { for_size };
            let (_, heights) = place(widget, width.max(widths.0));
            let height = heights.iter().sum::<i32>() + GAP * (heights.len() as i32 - 1);
            (height, height, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let (placed, heights) = place(widget, width);
            let used = heights.iter().sum::<i32>() + GAP * (heights.len() as i32 - 1);
            // Lines centered in any height beyond their own.
            let mut top = (height - used).max(0) / 2;
            let mut tops = Vec::with_capacity(heights.len());
            for height in &heights {
                tops.push(top);
                top += height + GAP;
            }
            for (child, x, child_width, line) in placed {
                let (_, height, _, _) = child.measure(gtk::Orientation::Vertical, child_width);
                // Centered on its line, so the text sits level with pills.
                let y = tops[line] + (heights[line] - height) / 2;
                child.size_allocate(&gtk::Allocation::new(x, y, child_width, height), -1);
            }
        }
    }
}
