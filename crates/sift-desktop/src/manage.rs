//! Changing the Drive: the pages that offer it, the question before and what
//! is said after.

use std::collections::HashSet;

use iced::widget::{
    Column, Space, button, center, checkbox, column, container, mouse_area, opaque, row, stack,
    text, text_input,
};
use iced::{Alignment, Element, Length, Task};
use sift_core::{
    Action, Duplicates, DuplicatesPage, Id, Index, Offer, Outcome, Question, TrashPage, Versions,
    human_bytes,
};
use sift_drive::{Engine, Queue};

use crate::app::{self, App, Page, Shown, ago, card, note, now};
use crate::design;

#[derive(Clone)]
pub enum Message {
    /// Do it, after a question where one is needed.
    Ask(Action),
    Confirm,
    Cancel,
    Undo,
    /// Take away what was said about the last actions.
    Dismiss,
    /// Do what waits after it failed.
    TryAgain,
    ForgetWaiting,
    /// Look for older versions of a file.
    FindVersions(Id),
    Versions(Id, Result<Versions, String>),
    /// Keep a copy instead of trashing it, or the other way around.
    Flip(Id),
    /// Show a file of the map in the bar above it.
    Choose(Option<Id>),
    /// Pick several things of the map.
    StartPicking,
    StopPicking,
    /// Pick this one too, or no longer.
    Pick(Id),
    StartRename(Id),
    StartFolder(Id),
    Name(String),
    SubmitName,
    StartMove(Id),
    StopMove,
}

/// What a name is being typed for.
enum Naming {
    Rename(Id),
    FolderIn(Id),
}

#[derive(Default)]
pub struct Manage {
    question: Option<(Action, Question)>,
    /// What waits, and what was done.
    pub queue: Queue,
    /// An answer that is not about an action.
    notice: Option<String>,
    flipped: HashSet<Id>,
    /// The file of the map that the bar shows, instead of the open folder.
    pub item: Option<Id>,
    /// What was picked on the map to go together. `None` when nothing is being
    /// picked.
    pub picked: Option<Vec<Id>>,
    naming: Option<(Naming, String)>,
    /// On its way to another folder.
    moving: Option<Id>,
}

fn send(message: Message) -> app::Message {
    app::Message::Manage(message)
}

impl Manage {
    pub fn ask_for_demo(&mut self, shown: Option<&Shown>) {
        if let Some(shown) = shown {
            let action = Action::Delete(shown.index.all_trash());
            self.question = shown.index.question(&action).map(|q| (action, q));
        }
    }

    pub fn wait_for_demo(&mut self, shown: Option<&Shown>) {
        let Some(chunk) = shown.and_then(|shown| shown.chunks.first()) else {
            return;
        };
        let action = Action::Trash(vec![chunk.id.clone()]);
        let outcome = Outcome {
            done: vec![chunk.id.clone()],
            bytes: chunk.bytes,
            skipped: Vec::new(),
        };
        self.queue = Queue {
            waiting: Action::doing([&action, &action]),
            last: Some((action, outcome)),
            ..Queue::default()
        };
    }

    /// Another folder is on the map.
    pub fn left_item(&mut self) {
        self.item = None;
        self.picked = None;
        self.naming = None;
    }

    /// Whether a tile of the map has a mark.
    pub fn marks(&self, id: &Id) -> bool {
        match &self.picked {
            Some(picked) => picked.contains(id),
            None => self.item.as_ref() == Some(id),
        }
    }

    /// Something picked can be gone after an update.
    pub fn keep_picked(&mut self, index: &Index) {
        if let Some(picked) = &mut self.picked {
            picked.retain(|id| index.item(id).is_some_and(|item| item.can_trash));
        }
    }

    pub fn pick_for_demo(&mut self, index: &Index, folder: &str) {
        let tiles = index.map(Some(folder), 800.0, 500.0).into_iter();
        self.picked = Some(tiles.filter_map(|tile| tile.id).take(2).collect());
    }

    /// What waits and what was done, each as a line above the page.
    pub fn waiting(&self, working: bool, closing: bool) -> Vec<Element<'_, app::Message>> {
        let queue = &self.queue;
        let mut lines = Vec::new();
        if let Some(waiting) = &queue.waiting {
            let when = |message| (!working).then_some(message);
            lines.push(if queue.paused {
                let why = queue.problem.as_deref().unwrap_or_default();
                line(
                    format!("{waiting}: {why}"),
                    [
                        small("Leave as it was", when(Message::ForgetWaiting)),
                        small("Try again", when(Message::TryAgain)),
                    ],
                )
            } else if closing {
                line(format!("{waiting}. Sift closes when that is done."), [])
            } else {
                line(format!("{waiting}. You can go on meanwhile."), [])
            });
        }
        let close = || small("Close", Some(Message::Dismiss));
        if !queue.paused
            && let Some(problem) = &queue.problem
        {
            lines.push(line(problem.clone(), [close()]));
        }
        if let Some(notice) = &self.notice {
            lines.push(line(notice.clone(), [close()]));
        }
        if let Some(said) = queue.said() {
            let undo = (!queue.undo().is_empty()).then(|| small("Undo", Some(Message::Undo)));
            lines.push(line(said, undo.into_iter().chain([close()])));
        }
        lines
    }

    /// Put an open question over the app.
    pub fn over<'a>(&'a self, app: Element<'a, app::Message>) -> Element<'a, app::Message> {
        let Some((_, question)) = &self.question else {
            return app;
        };
        let confirm = button(text(question.confirm).size(14))
            .on_press(send(Message::Confirm))
            .padding([9, 16])
            .style(if question.permanent {
                design::danger
            } else {
                design::primary
            });
        let cancel = button(text("Cancel").size(14))
            .on_press(send(Message::Cancel))
            .padding([9, 16])
            .style(design::quiet);
        let asked = container(
            column![
                text(&question.title).font(design::SEMIBOLD).size(18),
                text(&question.text).size(14).style(design::muted),
                row![Space::new().width(Length::Fill), cancel, confirm].spacing(8),
            ]
            .spacing(16),
        )
        .padding(24)
        .max_width(460)
        .style(design::card);
        let scrim = center(opaque(asked)).padding(16).style(design::scrim);
        stack![
            app,
            opaque(mouse_area(scrim).on_press(send(Message::Cancel)))
        ]
        .into()
    }
}

impl App {
    fn index(&self) -> Option<&Index> {
        self.shown.as_ref().map(|shown| &*shown.index)
    }

    /// Whether an action can start now.
    fn idle(&self) -> bool {
        !self.scanning && self.engine.is_some()
    }

    /// Put it behind what waits, and see that it gets done. The demo can ask,
    /// not act.
    fn act(&mut self, action: Action) -> Task<app::Message> {
        if matches!(action, Action::Move { .. }) {
            self.manage.moving = None;
        }
        self.manage.item = None;
        self.manage.picked = None;
        self.change(|engine| engine.add(action))
    }

    fn change(
        &mut self,
        what: impl FnOnce(&Engine) -> sift_drive::Result<()>,
    ) -> Task<app::Message> {
        self.manage.notice = None;
        let Some(engine) = &self.engine else {
            return Task::none();
        };
        if let Err(error) = what(engine) {
            self.error = Some(error.to_string());
        }
        self.show_index();
        self.work()
    }

    pub fn manage(&mut self, message: Message) -> Task<app::Message> {
        match message {
            Message::Ask(action) => {
                let question = self.index().and_then(|index| index.question(&action));
                match question {
                    Some(question) => self.manage.question = Some((action, question)),
                    None => return self.act(action),
                }
            }
            Message::Confirm => {
                if let Some((action, _)) = self.manage.question.take() {
                    return self.act(action);
                }
            }
            Message::Cancel => self.manage.question = None,
            Message::Undo => return self.change(Engine::undo),
            Message::TryAgain => return self.work(),
            Message::Dismiss | Message::ForgetWaiting => {
                self.manage.notice = None;
                if let Some(engine) = &self.engine {
                    if matches!(message, Message::Dismiss) {
                        engine.dismiss();
                    } else {
                        engine.forget_waiting();
                    }
                    self.show_index();
                }
            }
            Message::FindVersions(file) => {
                let id = file.clone();
                return self.with_engine(
                    move |engine| async move { engine.versions(&file).await },
                    move |found| {
                        send(Message::Versions(
                            id.clone(),
                            found.map_err(|error| error.to_string()),
                        ))
                    },
                );
            }
            Message::Versions(_, Err(error)) => self.error = Some(error),
            Message::Versions(file, Ok(found)) => {
                if found.ids.is_empty() {
                    self.manage.notice = Some("This file has no older versions.".into());
                } else {
                    return self.manage(Message::Ask(Action::DeleteVersions {
                        file,
                        versions: found.ids,
                        bytes: found.bytes,
                    }));
                }
            }
            Message::Flip(id) => {
                if !self.manage.flipped.remove(&id) {
                    self.manage.flipped.insert(id);
                }
            }
            Message::Choose(id) => {
                self.manage.naming = None;
                self.manage.item = id;
            }
            Message::StartPicking => {
                self.manage.picked = Some(self.manage.item.take().into_iter().collect());
            }
            Message::StopPicking => self.manage.picked = None,
            Message::Pick(_) if self.manage.moving.is_some() => {}
            Message::Pick(id) => {
                // The first one goes along with the file that was chosen.
                let before = self.manage.picked.is_some();
                let chosen = self.manage.item.take();
                let picked = self.manage.picked.get_or_insert_default();
                picked.extend(chosen.filter(|chosen| *chosen != id));
                match picked.iter().position(|one| *one == id) {
                    Some(at) if before => drop(picked.remove(at)),
                    _ => picked.push(id),
                }
                self.manage.naming = None;
            }
            Message::StartRename(id) => {
                let name = self.index().map(|index| index.name_of(&id));
                self.manage.naming = Some((Naming::Rename(id), name.unwrap_or_default()));
            }
            Message::StartFolder(id) => {
                self.manage.naming = Some((Naming::FolderIn(id), String::new()));
            }
            Message::Name(value) => {
                if let Some((_, name)) = &mut self.manage.naming {
                    *name = value;
                }
            }
            Message::SubmitName => {
                let Some((naming, name)) = &self.manage.naming else {
                    return Task::none();
                };
                if let Err(why) = sift_core::check_name(name) {
                    self.error = Some(why.into());
                    return Task::none();
                }
                let name = name.clone();
                let action = match naming {
                    Naming::Rename(id) => Action::Rename {
                        id: id.clone(),
                        name,
                    },
                    Naming::FolderIn(id) => Action::CreateFolder {
                        parent: id.clone(),
                        name,
                    },
                };
                self.manage.naming = None;
                return self.act(action);
            }
            Message::StartMove(id) => {
                self.manage.moving = Some(id);
                self.manage.item = None;
            }
            Message::StopMove => self.manage.moving = None,
        }
        Task::none()
    }

    /// What can be done with the chosen file or the open folder, above the
    /// map.
    pub fn item_bar<'a>(&'a self, index: &'a Index) -> Option<Element<'a, app::Message>> {
        if let Some((naming, name)) = &self.manage.naming {
            let (hint, done) = match naming {
                Naming::Rename(_) => ("New name", "Rename"),
                Naming::FolderIn(_) => ("Name of the new folder", "Create"),
            };
            return Some(
                row![
                    text_input(hint, name)
                        .on_input(|value| send(Message::Name(value)))
                        .on_submit(send(Message::SubmitName))
                        .padding(8)
                        .size(14)
                        .width(320)
                        .style(design::input),
                    small(done, Some(Message::SubmitName)),
                    small("Cancel", Some(Message::Choose(self.manage.item.clone()))),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            );
        }
        if let Some(moving) = &self.manage.moving {
            let here = self.at.clone().filter(|to| index.can_move(moving, to));
            let said = format!(
                "Moving “{}”. Open the folder it should go to.",
                index.name_of(moving)
            );
            return Some(
                row![
                    text(said).size(13).width(Length::Fill),
                    button(text("Move here").size(13))
                        .on_press_maybe(here.map(|to| send(Message::Ask(Action::Move {
                            id: moving.clone(),
                            to,
                        }))))
                        .padding([6, 12])
                        .style(design::primary),
                    small("Cancel", Some(Message::StopMove)),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            );
        }
        if let Some(picked) = &self.manage.picked {
            let trash = Message::Ask(Action::Trash(picked.clone()));
            return Some(
                row![
                    text(index.picked(picked)).size(13).width(Length::Fill),
                    button(text("Move to trash").size(13))
                        .on_press_maybe((!picked.is_empty()).then(|| send(trash)))
                        .padding([6, 12])
                        .style(design::primary),
                    small("Cancel", Some(Message::StopPicking)),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            );
        }
        let item = index.item(self.manage.item.as_ref().or(self.at.as_ref())?)?;
        let id = item.id.clone();
        let mut line = row![
            text(item.name).font(design::SEMIBOLD).size(14),
            text(item.detail).size(13).style(design::muted),
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let mut offer = |label, message| {
            line = std::mem::replace(&mut line, row![]).push(small(label, Some(message)));
        };
        if item.can_pick {
            offer("Select", Message::StartPicking);
        }
        if item.can_hold {
            offer("New folder", Message::StartFolder(id.clone()));
        }
        if item.can_change || item.computer {
            offer("Rename", Message::StartRename(id.clone()));
        }
        if item.can_change {
            offer("Move", Message::StartMove(id.clone()));
        }
        if self.manage.item.is_some() && item.can_change {
            offer("Older versions", Message::FindVersions(id.clone()));
        }
        if item.can_trash {
            offer(
                "Move to trash",
                Message::Ask(Action::Trash(vec![id.clone()])),
            );
        }
        if item.computer {
            offer("Remove computer", Message::Ask(Action::RemoveComputer(id)));
        }
        Some(line.into())
    }

    pub fn chunks_page<'a>(&'a self, shown: &'a Shown) -> Element<'a, app::Message> {
        let rows = shown.chunks.iter().map(|chunk| {
            let mut about = column![text(&chunk.name).size(14), note(&chunk.why)].spacing(4);
            if !chunk.place.is_empty() {
                about = about.push(note(&chunk.place));
            }
            let mut line = row![
                about.width(Length::Fill),
                text(human_bytes(chunk.bytes))
                    .font(design::SEMIBOLD)
                    .size(14),
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            let offer = chunk.reason.offer();
            if chunk.folder && offer != Offer::OpenTrash {
                line = line.push(
                    button(text("Look inside").size(13))
                        .on_press(app::Message::Enter(Some(chunk.id.clone())))
                        .padding([6, 10])
                        .style(design::quiet),
                );
            }
            match offer {
                Offer::Trash => line.push(small(
                    "Move to trash",
                    Some(Message::Ask(Action::Trash(vec![chunk.id.clone()]))),
                )),
                Offer::Versions => line.push(small(
                    "Older versions",
                    Some(Message::FindVersions(chunk.id.clone())),
                )),
                Offer::OpenTrash => line.push(
                    button(text("Open trash").size(13))
                        .on_press(app::Message::Go(Page::Trash))
                        .padding([6, 10])
                        .style(design::quiet),
                ),
                Offer::Look => line,
            }
            .into()
        });
        let list = if shown.chunks.is_empty() {
            card(note("Nothing big that looks like it could go."))
        } else {
            card(Column::with_children(rows).spacing(16))
        };
        column![note(
            "What would free the most space and is least likely to be missed comes first. Nothing is counted twice.",
        )]
        .push(list)
        .push(self.empty_folders(shown))
        .spacing(16)
        .into()
    }

    fn empty_folders<'a>(&'a self, shown: &'a Shown) -> Option<Element<'a, app::Message>> {
        const NAMED: usize = 8;
        let ids = &shown.empty_folders;
        if ids.is_empty() {
            return None;
        }
        let names = ids.iter().take(NAMED).map(|id| {
            let index = &shown.index;
            note(format!("{} › {}", index.place(id), index.name_of(id)))
        });
        let mut list = column![
            row![
                text(sift_core::count(
                    ids.len() as u64,
                    "empty folder",
                    "empty folders"
                ))
                .font(design::SEMIBOLD)
                .size(15)
                .width(Length::Fill),
                small(
                    "Move to trash",
                    Some(Message::Ask(Action::Trash(ids.clone())))
                ),
            ]
            .align_y(Alignment::Center)
        ]
        .extend(names)
        .spacing(6);
        if ids.len() > NAMED {
            list = list.push(note(format!("and {} more", ids.len() - NAMED)));
        }
        Some(card(list))
    }

    pub fn duplicates_page<'a>(&'a self, page: &'a DuplicatesPage) -> Element<'a, app::Message> {
        let mut top = column![text(page.summary()).size(14)].spacing(12);
        if page.unread > 0 {
            top = top
                .push(note(
                    "Sift asks Proton for the checksums of these files. It does not download them. \
                     You can stop at any time and go on later.",
                ))
                .push(
                    button(text("Compare files").size(14))
                        .on_press_maybe(self.idle().then_some(app::Message::Compare))
                        .padding([8, 14])
                        .style(design::primary),
                );
        }
        let chosen: Vec<Id> = page
            .sets
            .iter()
            .flat_map(|set| set.chosen(&self.manage.flipped))
            .map(|copy| copy.id.clone())
            .collect();
        if !chosen.is_empty() {
            let label = format!(
                "Move {} to the trash",
                sift_core::count(chosen.len() as u64, "copy", "copies")
            );
            top = top.push(
                button(text(label).size(14))
                    .on_press(send(Message::Ask(Action::TrashCopies(chosen))))
                    .padding([8, 14])
                    .style(design::primary),
            );
        }
        let sets = page.sets.iter().map(|set| self.duplicate(set));
        column![
            card(top),
            Column::with_children(sets).spacing(8),
            note(
                "Ticked copies go to the trash. Copies on computers, in Photos and shared ones are not ticked by themselves. \
                 Files under 1 MB, files with older versions and files without a checksum can be missing."
            ),
        ]
        .spacing(16)
        .into()
    }

    fn duplicate<'a>(&'a self, set: &'a Duplicates) -> Element<'a, app::Message> {
        let flipped = &self.manage.flipped;
        let chosen: HashSet<&Id> = set.chosen(flipped).map(|copy| &copy.id).collect();
        // One always stays, so the last one cannot be ticked.
        let last = chosen.len() + 1 >= set.copies.len();
        let mut rows = column![
            row![
                text(set.title())
                    .font(design::SEMIBOLD)
                    .size(14)
                    .width(Length::Fill),
                text(format!("{} extra", human_bytes(set.extra))).size(14),
            ]
            .spacing(12)
        ]
        .spacing(8);
        for (n, copy) in set.copies.iter().enumerate() {
            let goes = chosen.contains(&copy.id);
            let id = copy.id.clone();
            let mut label = format!("{} › {}", copy.place, copy.name);
            if n == 0 && !goes && !chosen.is_empty() {
                label += &format!(" stays. {}", set.keep);
            }
            rows = rows.push(
                checkbox(goes)
                    .label(label)
                    .size(16)
                    .text_size(13)
                    .on_toggle_maybe(
                        (goes || !last).then_some(move |_| send(Message::Flip(id.clone()))),
                    ),
            );
        }
        card(rows)
    }

    pub fn trash_page<'a>(&'a self, page: &'a TrashPage) -> Element<'a, app::Message> {
        let mut top = row![text(page.summary()).size(14).width(Length::Fill)]
            .spacing(12)
            .align_y(Alignment::Center);
        if page.found == 0 {
            return card(top);
        }
        let all = self.index().map(Index::all_trash).unwrap_or_default();
        top = top.push(
            button(text("Empty trash").size(14))
                .on_press(send(Message::Ask(Action::Delete(all))))
                .padding([8, 14])
                .style(design::danger),
        );
        let rows = page.items.iter().map(|item| {
            let since = item.since.map_or_else(
                || "In the trash".into(),
                |time| format!("Trashed {}", ago(now() - time)),
            );
            row![
                column![text(&item.name).size(14), note(since)]
                    .spacing(4)
                    .width(Length::Fill),
                text(human_bytes(item.bytes))
                    .font(design::SEMIBOLD)
                    .size(14),
                small(
                    "Restore",
                    Some(Message::Ask(Action::Restore(vec![item.id.clone()])))
                ),
                small(
                    "Delete",
                    Some(Message::Ask(Action::Delete(vec![item.id.clone()])))
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
        });
        column![card(top), card(Column::with_children(rows).spacing(16))]
            .spacing(16)
            .into()
    }
}

fn small<'a>(label: &'a str, message: Option<Message>) -> Element<'a, app::Message> {
    button(text(label).size(13))
        .on_press_maybe(message.map(send))
        .padding([6, 10])
        .style(design::quiet)
        .into()
}

fn line<'a>(
    said: String,
    buttons: impl IntoIterator<Item = Element<'a, app::Message>>,
) -> Element<'a, app::Message> {
    container(
        row![text(said).size(13).width(Length::Fill)]
            .extend(buttons)
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .padding([8, 16])
    .width(Length::Fill)
    .style(design::notice)
    .into()
}
