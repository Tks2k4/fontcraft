//! The fonts in the menu of the tray's icon: what it shows of them, and what a pick there does,
//! which is what the window's command or switch does.

use std::collections::HashSet;
use std::sync::Arc;

use craft::behavior::Mixed;
use craft::egui::Context;
use craft::ui::runtime::commands::FireSource;
use craft_font_activation::FaceState;
use craft_font_library::{FaceId, View};

use super::activation::{Target, wanted};
use super::commands::LibraryCommand;
use super::{Action, Library, Problem, sidebar};
use crate::tray::{Entry, Mark, Menu, Pick, title};

/// What the menu and its picks keep between frames.
#[derive(Default)]
pub(super) struct State {
    /// The counts of the collections, for what they were counted from: the snapshot's address
    /// and generation, the user data's revision and the activation state's generation.
    counts: Option<((usize, u64, u64, u64), Vec<(u32, u32, u32)>)>,
    /// The picks the worker isn't done with.
    watch: Option<Watch>,
    /// A pick asks something in the window.
    asks: bool,
}

/// What picks set going, watched for what the user has to be told.
struct Watch {
    faces: HashSet<FaceId>,
    /// What the window reported before them.
    error: Option<String>,
    problem: Option<Problem>,
}

impl Library {
    /// What the menu shows now.
    pub(crate) fn tray_menu(&mut self) -> Menu {
        let state = self.activation.state_arc();
        let key = (Arc::as_ptr(&self.snapshot) as usize, self.snapshot.generation, self.marks.revision(), state.generation);
        if self.tray_menu.counts.as_ref().is_none_or(|(have, _)| *have != key) {
            let ids: Vec<_> = self.marks.data().collections.iter().map(|c| c.id).collect();
            let counts = ids.into_iter().map(|id| sidebar::count_view(self, &state, &View::Collection(id))).collect();
            self.tray_menu.counts = Some((key, counts));
        }
        let allowed = state.refused.is_none();
        let counts = self.tray_menu.counts.as_ref().map_or(&[][..], |(_, counts)| counts.as_slice());
        let collections = self
            .marks
            .data()
            .collections
            .iter()
            .zip(counts)
            .map(|(collection, &counts)| {
                let changeable = counts.1 > 0;
                let mark = match sidebar::dot_value(counts) {
                    Mixed::Same(true) if changeable => Mark::On,
                    Mixed::Mixed => Mark::Mixed,
                    _ => Mark::Off,
                };
                Entry { id: collection.id, title: title(&collection.name), mark, enabled: allowed && changeable }
            })
            .collect();
        // A face that is only implied goes with the active one of its file.
        let on = state.faces().any(|(_, face)| wanted(face) && *face != FaceState::Implied);
        Menu { deactivate_all: allowed && on, collections }
    }

    /// Carries out `pick` as it stands now, which may differ from what the open menu showed.
    pub(crate) fn tray_pick(&mut self, ctx: &Context, pick: Pick) {
        let state = self.activation.state_arc();
        if state.refused.is_some() {
            return;
        }
        let asking = |library: &Library| library.actions.iter().any(|action| matches!(action, Action::AskActivate(..)));
        let (error, problem) = (state.error.clone(), self.problem.clone());
        let faces: Vec<FaceId> = match pick {
            Pick::DeactivateAll => {
                let faces = state.faces().filter(|(_, face)| wanted(face)).map(|(id, _)| id).collect();
                self.run(ctx, LibraryCommand::DeactivateAll, FireSource::Menu);
                faces
            }
            Pick::Collection(id) => {
                // A question not yet shown is answered first.
                if asking(self) {
                    self.tray_menu.asks = true;
                    return;
                }
                // It may be gone, or have nothing to change by now, as its switch then is off.
                if !self.marks.data().collections.iter().any(|c| c.id == id) {
                    return;
                }
                let view = View::Collection(id);
                let counts = sidebar::count_view(self, &state, &view);
                if counts.1 == 0 {
                    return;
                }
                let faces = self.target_faces(&Target::View(view.clone()));
                sidebar::switch(self, ctx, view, sidebar::dot_value(counts) != Mixed::Same(true));
                faces
            }
        };
        if matches!(pick, Pick::Collection(_)) && asking(self) {
            self.tray_menu.asks = true;
        } else {
            let watch = self.tray_menu.watch.get_or_insert_with(|| Watch { faces: HashSet::new(), error, problem });
            watch.faces.extend(faces);
        }
    }

    /// Whether picks are still watched.
    pub(crate) fn tray_watching(&self) -> bool {
        self.tray_menu.watch.is_some()
    }

    /// Whether the window has to show for what a pick led to, once for each reason: a question,
    /// an error, or fonts that were refused.
    pub(crate) fn tray_needs_window(&mut self) -> bool {
        let asked = std::mem::take(&mut self.tray_menu.asks);
        let Some(watch) = &self.tray_menu.watch else { return asked };
        // Read before the state, so an idle worker's last state is the one looked at.
        let working = self.activation.working();
        let state = self.activation.latest_state();
        let reports = self.activation_ui.asks(&state)
            || (state.error.is_some() && state.error != watch.error)
            || (self.problem.is_some() && self.problem != watch.problem);
        let done = !working && !watch.faces.iter().any(|&face| *state.face(face) == FaceState::Pending || self.copies.moving(face));
        let refused = done && watch.faces.iter().any(|&face| matches!(state.face(face), FaceState::Failed(_) | FaceState::Blocked(_)));
        if reports || done {
            self.tray_menu.watch = None;
        }
        asked || reports || refused
    }
}

/// For the app's tests, which can't reach the library's insides.
#[cfg(test)]
impl Library {
    /// Adds `folder` to the library.
    pub(crate) fn read_folder(&mut self, folder: &std::path::Path) {
        self.add_folders(vec![folder.to_path_buf()]);
    }

    /// A new collection of every face in the library, once it has read `faces` of them.
    pub(crate) fn collect_all(&mut self, faces: usize) -> Option<craft_font_library::MarkId> {
        let all: Vec<FaceId> = self.snapshot.faces.iter().filter(|face| face.in_library()).map(|face| face.id).collect();
        if all.len() != faces {
            return None;
        }
        let id = self.marks.create_collection("Posters", 0).expect("the collection is made");
        self.marks.add_to_collection(id, &all).expect("the fonts are collected");
        Some(id)
    }
}
