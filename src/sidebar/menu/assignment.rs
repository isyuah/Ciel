use super::*;
use crate::ChatId;

pub(super) fn filtered_projects(s: &State) -> Vec<usize> {
    let filter = &s.nav.menu.filter;
    s.nav
        .catalog
        .projects
        .iter()
        .enumerate()
        .filter(|(_, project)| {
            let roots: Vec<String> = project
                .roots
                .iter()
                .map(|r| r.path.to_string_lossy().into_owned())
                .collect();
            let mut fields: Vec<&str> = Vec::with_capacity(roots.len() + 1);
            fields.push(project.name.as_str());
            for root in &roots {
                fields.push(root.as_str());
            }
            filter.matches(&fields)
        })
        .map(|(i, _)| i)
        .collect()
}

pub(super) fn filtered_sections(s: &State) -> Vec<usize> {
    let filter = &s.nav.menu.filter;
    s.nav
        .catalog
        .sections
        .iter()
        .enumerate()
        .filter(|(_, section)| section.id != catalog::PINNED && filter.matches(&[&section.name]))
        .map(|(i, _)| i)
        .collect()
}

pub(super) fn projects(s: &State, id: ChatId) -> El {
    let current = s.sessions[id].workspace.project_id.as_deref();
    let active = s.nav.menu.filter.active();
    let matches = filtered_projects(s);
    let highlighted = s.nav.menu.filter.highlighted(matches.len());
    let mut list = if active {
        col().key("project-list")
    } else {
        back(id).key("project-list")
    };
    if !active && current.is_some() {
        list = list.child(command(&ic::MINUS, "移出项目", move |s, _| {
            sync::assign(s, id, "")
        }));
    }
    if matches.is_empty() && active {
        return list.child(type_filter::empty("没有匹配的项目"));
    }
    for (pos, idx) in matches.into_iter().enumerate() {
        let project = &s.nav.catalog.projects[idx];
        let key = project.id.clone();
        let selected = current == Some(&key);
        let mut item = action(&ic::FOLDER, &project.name, selected)
            .key(format!("move-project-{}", project.id))
            .on_press(move |s: &mut State| {
                s.menu = None;
                if !selected {
                    sync::assign(s, id, &key);
                }
            });
        if highlighted == Some(pos) {
            item = item.fill(accent().alpha(0.16));
        }
        list = list.child(item);
    }
    if !active {
        list = list.child(action(&ic::FOLDER_ADD_LEFT, "打开项目…", false).on_press(open_folder));
    }
    list
}

pub(super) fn sections(s: &State, id: ChatId) -> El {
    let current = s.sessions[id].workspace.section["id"].as_str();
    let active = s.nav.menu.filter.active();
    let matches = filtered_sections(s);
    let highlighted = s.nav.menu.filter.highlighted(matches.len());
    let mut list = if active {
        col().key("section-list")
    } else {
        back(id).key("section-list").child(command(
            &ic::GRID_PLUS,
            "新建分组并移入",
            move |s, tx| edit(s, Edit::Create(Some(id)), "", tx),
        ))
    };
    if !active && let Some(section) = current {
        list = list.child(command(&ic::MINUS, "移出分组", move |s, _| {
            catalog::move_thread(s, id, None, None)
        }));
        let positions = &s.nav.catalog.positions;
        let mut members: Vec<_> = s
            .sessions
            .iter()
            .filter(|c| !c.meta.archived && !c.meta.deleted && c.workspace.section["id"] == section)
            .filter_map(|c| c.meta.thread.as_ref())
            .filter(|key| positions.contains_key(*key))
            .collect();
        members.sort_unstable_by_key(|key| positions[*key]);
        if let Some(index) = members
            .iter()
            .position(|key| Some(*key) == s.sessions[id].meta.thread.as_ref())
        {
            list = reorder(list, &members, index, move |s, before| {
                let section = s.sessions[id].workspace.section["id"]
                    .as_str()
                    .map(str::to_owned);
                catalog::move_thread(s, id, section, before);
            });
        }
    }
    if matches.is_empty() && active {
        return list.child(type_filter::empty("没有匹配的分组"));
    }
    for (pos, idx) in matches.into_iter().enumerate() {
        let section = &s.nav.catalog.sections[idx];
        let key = section.id.clone();
        let selected = current == Some(&key);
        let mut item = action(&ic::BULLET_LIST, &section.name, selected)
            .key(format!("move-section-{}", section.id))
            .on_press(move |s: &mut State| {
                s.menu = None;
                if !selected {
                    catalog::move_thread(s, id, Some(key.clone()), None);
                }
            });
        if highlighted == Some(pos) {
            item = item.fill(accent().alpha(0.16));
        }
        list = list.child(item);
    }
    list
}
