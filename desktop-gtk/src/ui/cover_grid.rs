//! Cover grid that fills its width, and the fixed-ratio cover frame used by manga cards.

use gtk4::glib;
use gtk4::prelude::*;

/// Natural cover width, also the narrowest a grid column's cover gets.
pub const COVER_WIDTH: i32 = 156;
/// Grid gap; with the card buttons' 4px padding, covers sit 16px apart.
const GAP: i32 = 8;
/// Grid side margin; with the card padding, covers line up with the toolbar's 16px.
const MARGIN: i32 = 12;

/// Height of a 2:3 cover of the given width.
pub const fn cover_height(width: i32) -> i32 {
    (width * 3 + 1) / 2
}

glib::wrapper! {
    pub struct CoverLayout(ObjectSubclass<imp::CoverLayout>)
        @extends gtk4::LayoutManager;
}

glib::wrapper! {
    pub struct GridLayout(ObjectSubclass<imp::GridLayout>)
        @extends gtk4::LayoutManager;
}

/// A 2:3 frame and the picture inside it. The picture's own size is ignored, so a cover
/// that loads late never resizes anything.
pub fn cover_frame() -> (gtk4::Box, gtk4::Picture) {
    let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    frame.set_layout_manager(Some(glib::Object::new::<CoverLayout>()));
    frame.set_overflow(gtk4::Overflow::Hidden);
    frame.add_css_class("manga-cover-frame");

    let picture = gtk4::Picture::new();
    picture.set_content_fit(gtk4::ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.add_css_class("manga-cover");
    frame.append(&picture);
    (frame, picture)
}

/// A scrolled grid of equally sized cards: as many columns as fit, sharing the full width.
pub fn cover_grid() -> (gtk4::ScrolledWindow, gtk4::Box) {
    let grid = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    grid.set_layout_manager(Some(glib::Object::new::<GridLayout>()));
    grid.set_margin_start(MARGIN);
    grid.set_margin_end(MARGIN);
    grid.set_margin_bottom(MARGIN);
    grid.set_valign(gtk4::Align::Start);

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&grid)
        .build();
    (scroll, grid)
}

/// Visible children of `widget`, in order.
fn children(widget: &gtk4::Widget) -> impl Iterator<Item = gtk4::Widget> {
    std::iter::successors(widget.first_child(), gtk4::Widget::next_sibling)
        .filter(WidgetExt::should_layout)
}

/// Column count and width. The count depends only on the width, so a few cards keep the
/// same size as many.
fn columns(width: i32, min_width: i32) -> (i32, i32) {
    let count = ((width + GAP) / (min_width + GAP).max(1)).max(1);
    (count, (width - GAP * (count - 1)) / count)
}

/// Widest minimum width among the cards.
fn min_card_width(widget: &gtk4::Widget) -> i32 {
    children(widget)
        .map(|child| child.measure(gtk4::Orientation::Horizontal, -1).0)
        .max()
        .unwrap_or(0)
}

/// Tallest card at `width`; every card gets this height.
fn row_height(widget: &gtk4::Widget, width: i32) -> i32 {
    children(widget)
        .map(|child| child.measure(gtk4::Orientation::Vertical, width).1)
        .max()
        .unwrap_or(0)
}

mod imp {
    use super::{COVER_WIDTH, GAP, children, columns, cover_height, min_card_width, row_height};
    use gtk4::glib;
    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;

    #[derive(Default)]
    pub struct CoverLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for CoverLayout {
        const NAME: &'static str = "KomaCoverLayout";
        type Type = super::CoverLayout;
        type ParentType = gtk4::LayoutManager;
    }

    impl ObjectImpl for CoverLayout {}

    impl LayoutManagerImpl for CoverLayout {
        fn request_mode(&self, _widget: &gtk4::Widget) -> gtk4::SizeRequestMode {
            gtk4::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            _widget: &gtk4::Widget,
            orientation: gtk4::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let size = match orientation {
                gtk4::Orientation::Horizontal => COVER_WIDTH,
                _ if for_size < 0 => cover_height(COVER_WIDTH),
                _ => cover_height(for_size),
            };
            (size, size, -1, -1)
        }

        fn allocate(&self, widget: &gtk4::Widget, width: i32, height: i32, _baseline: i32) {
            for child in children(widget) {
                // GTK wants a child measured before it is allocated.
                child.measure(gtk4::Orientation::Horizontal, -1);
                child.size_allocate(&gtk4::Allocation::new(0, 0, width, height), -1);
            }
        }
    }

    #[derive(Default)]
    pub struct GridLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for GridLayout {
        const NAME: &'static str = "KomaCoverGridLayout";
        type Type = super::GridLayout;
        type ParentType = gtk4::LayoutManager;
    }

    impl ObjectImpl for GridLayout {}

    impl LayoutManagerImpl for GridLayout {
        fn request_mode(&self, _widget: &gtk4::Widget) -> gtk4::SizeRequestMode {
            gtk4::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk4::Widget,
            orientation: gtk4::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let min_width = min_card_width(widget);
            if orientation == gtk4::Orientation::Horizontal {
                return (min_width, min_width, -1, -1);
            }
            let width = if for_size < 0 { min_width } else { for_size };
            let (count, card_width) = columns(width, min_width);
            let cards = i32::try_from(children(widget).count()).unwrap_or(i32::MAX);
            let rows = cards / count + i32::from(cards % count != 0);
            let height = (rows * (row_height(widget, card_width) + GAP) - GAP).max(0);
            (height, height, -1, -1)
        }

        fn allocate(&self, widget: &gtk4::Widget, width: i32, _height: i32, _baseline: i32) {
            let (count, card_width) = columns(width, min_card_width(widget));
            let height = row_height(widget, card_width);
            // Pixels left by rounding go into the gaps, so the last column ends at the edge.
            let spare = width - count * card_width - (count - 1) * GAP;
            for (index, child) in (0..).zip(children(widget)) {
                let (row, column) = (index / count, index % count);
                let x = column * (card_width + GAP) + column * spare / (count - 1).max(1);
                let y = row * (height + GAP);
                child.size_allocate(&gtk4::Allocation::new(x, y, card_width, height), -1);
            }
        }
    }
}
