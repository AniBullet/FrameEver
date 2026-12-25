use std::path::PathBuf;

use gpui::{Context, Window};

use super::{LibraryWindow, ViewState};
use crate::library::places::Place;

impl LibraryWindow {
    pub(crate) fn reveal_library_project(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shown {
            return;
        }
        self.expect_library_reveal(path);
        self.refresh_library(window, cx);
    }

    pub(super) fn expect_library_reveal(&mut self, path: PathBuf) {
        self.library.pending_selection = Some(path);
        self.library.pending_play = false;
        self.library.pending_reveal = true;
    }

    pub(super) fn show_library_everything(&mut self, cx: &mut Context<Self>) {
        self.library.organizer.place = Place::All;
        self.change_library_view(cx, ViewState::clear_filters);
        self.clear_search(cx);
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::{
        library::{
            MediaKind,
            view::{Compression, Entry, StatusFilter, Tab},
        },
        session::RecordingSession,
    };

    fn entry(name: &str, kind: MediaKind) -> Entry {
        Entry {
            path: PathBuf::from(format!("{name}.ever")),
            kind,
            name: name.to_owned(),
            size: 0,
            duration: None,
            created_millis: 0.,
            exports: Vec::new(),
            compression: Compression::None,
            compressible: false,
            clip_count: 1,
            thumbnail: None,
            thumbnail_version: None,
            screenshot: None,
            opens_editor: true,
            audio_only: false,
            id: None,
            rebuilt: None,
            app_icon: None,
        }
    }

    fn open(
        cx: &mut gpui::TestAppContext,
    ) -> (
        gpui::Entity<LibraryWindow>,
        &mut gpui::VisualTestContext,
        PathBuf,
    ) {
        let session = cx.update(RecordingSession::init);
        let (library, cx) =
            cx.add_window_view(move |window, cx| LibraryWindow::new(session, window, cx));
        library.update(cx, |library, _| library.shown = true);
        let copy = entry("Bug copy", MediaKind::Studio);
        let path = copy.path.clone();
        library.update_in(cx, |library, window, cx| {
            library.set_library_entries(
                vec![entry("Bug", MediaKind::Instant)],
                Vec::new(),
                Default::default(),
                window,
                cx,
            );
        });
        library.update_in(cx, |library, _, cx| {
            library.change_library_view(cx, |state| {
                state.tab = Tab::Instant;
                state.toggle_status(StatusFilter::NotExported);
            });
            library.library.organizer.place = Place::Pinned;
            library.expect_library_reveal(path.clone());
            library.search = "bug".to_owned();
        });
        library.update_in(cx, |library, window, cx| {
            library.set_library_entries(
                vec![entry("Bug", MediaKind::Instant), copy],
                Vec::new(),
                Default::default(),
                window,
                cx,
            );
        });
        (library, cx, path)
    }

    #[gpui::test]
    fn a_finished_copy_the_view_hides_switches_the_library_to_all_and_is_selected(
        cx: &mut gpui::TestAppContext,
    ) {
        let (library, cx, path) = open(cx);

        library.read_with(cx, |library, _| {
            let page = &library.library;
            assert_eq!(page.state.tab, Tab::All);
            assert!(page.state.statuses.is_empty());
            assert_eq!(page.organizer.place, Place::All);
            assert!(library.search.is_empty());
            assert_eq!(page.selection.single(), Some(Path::new(&path)));
        });
    }
}
