use super::{Group, browser::Scope, catalog};
use crate::{ChatId, State, ui};
use rune::{El, el};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Item {
    Project(String),
    Thread(ChatId),
}

pub(super) fn in_ordered_section(s: &State, id: ChatId) -> bool {
    let chat = &s.sessions[id];
    let Some(section) = chat.workspace.section["id"].as_str() else {
        return false;
    };
    let ordered = match s.nav.browser.as_ref().map(|b| &b.scope) {
        Some(Scope::Group(Group::Section(key))) => section == key,
        Some(Scope::Pinned) => section == catalog::PINNED,
        Some(_) => false,
        None => section == catalog::PINNED || (s.prefs.project_view && !catalog::pinned(s, id)),
    };
    ordered
        && !chat.meta.deleted
        && !chat.meta.archived
        && chat
            .meta
            .thread
            .as_ref()
            .is_some_and(|t| s.nav.catalog.positions.contains_key(t))
}

pub(super) fn indicator(after: bool) -> El {
    let line = el().h(2.).radius(1.).fill(ui::accent());
    if after {
        line.key("drag-indicator-bottom")
            .pin(Some(8.), None, Some(8.), Some(0.))
    } else {
        line.key("drag-indicator-top")
            .pin(Some(8.), Some(0.), Some(8.), None)
    }
}

impl Item {
    pub(super) fn source(&self, area: El, name: &str) -> El {
        area.drag_payload(self.clone())
            .drag_preview_label(name.to_owned())
            .on_payload_drag_start(|s: &mut State, _, _| s.tip = None)
            .on_payload_drag_end(|s: &mut State, _, _| s.nav.insertion = None)
    }

    fn accepts(&self, s: &State, source: &Self) -> bool {
        if self == source {
            return false;
        }
        match (source, self) {
            (Self::Project(id), Self::Project(_)) => s.nav.catalog.project(id).is_some(),
            (Self::Thread(from), Self::Thread(to)) => {
                in_ordered_section(s, *from)
                    && s.sessions[*from].workspace.section["id"]
                        == s.sessions[*to].workspace.section["id"]
            }
            _ => false,
        }
    }

    pub(super) fn target(self, s: &State, mut line: El) -> El {
        if let Some((target, after)) = &s.nav.insertion
            && target == &self
        {
            line = line.child(indicator(*after));
        }
        let accept = self.clone();
        let target = self.clone();
        line.accepts_payload(move |s: &State, payload| {
            payload
                .downcast_ref::<Self>()
                .is_some_and(|source| accept.accepts(s, source))
        })
        .on_payload_hover(move |s: &mut State, hover, _| {
            if let Some(p) = hover.point() {
                s.nav.insertion = Some((target.clone(), p.y >= p.h / 2.));
            } else if s
                .nav
                .insertion
                .as_ref()
                .is_some_and(|(item, _)| item == &target)
            {
                s.nav.insertion = None;
            }
        })
        .on_payload_drop_as(move |s: &mut State, source: &Self, p, _| {
            self.insert(s, source, p.y >= p.h / 2.);
        })
    }

    // The server inserts before an ID. Dropping below the last sibling appends it.
    fn insert(&self, s: &mut State, source: &Self, after: bool) {
        let catalog = &s.nav.catalog;
        match (source, self) {
            (Self::Project(from), Self::Project(to)) => {
                let start = catalog.project_position(from).unwrap();
                let end = catalog.project_position(to).unwrap() + usize::from(after);
                if end != start && end != start + 1 {
                    let before = catalog.projects.get(end).map(|p| p.id.clone());
                    catalog::move_project(s, from, before);
                }
            }
            (Self::Thread(from), Self::Thread(to)) => {
                let section = s.sessions[*to].workspace.section["id"].as_str().unwrap();
                let members = catalog::section_members(s, section);
                let position = |id: ChatId| {
                    let thread = s.sessions[id].meta.thread.as_ref().unwrap();
                    members.iter().position(|key| *key == thread).unwrap()
                };
                let start = position(*from);
                let end = position(*to) + usize::from(after);
                if end != start && end != start + 1 {
                    let before = members.get(end).map(|key| (*key).clone());
                    catalog::move_thread(s, *from, Some(section.to_owned()), before);
                }
            }
            _ => unreachable!(),
        }
    }
}
