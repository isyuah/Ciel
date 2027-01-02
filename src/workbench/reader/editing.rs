use super::*;

pub(super) fn toggle(s: &mut State, id: u64, tx: &mut Tx) {
    let file = tab(s, id);
    if file.baseline.is_some() {
        file.baseline = None;
    } else {
        file.baseline = Some(file.document.as_ref().unwrap().edit.text.clone());
        file.preview = false;
        tx.focus(format!("source-{id}"), false);
    }
}

pub(super) fn change(s: &mut State, id: u64) {
    let file = tab(s, id);
    let doc = file.document.as_mut().unwrap();
    doc.reindex();
    file.dirty = doc.edit.text != *file.baseline.as_ref().unwrap();
    if let Some(note) = &mut file.note {
        note.location = doc.locate(&note.code);
    }
    if let Some(find) = &mut file.find {
        find.request(doc, true);
    }
    if !file.dirty && file.conflict.is_some() {
        s.workbench.reader.watch = None;
    }
}

pub(super) fn save(s: &mut State, id: u64) {
    let reader = &mut s.workbench.reader;
    if !reader.dirty(id)
        || reader
            .docs
            .values()
            .any(|f| f.path == reader.docs[&id].path && f.saving.is_some())
    {
        return;
    }
    let file = reader.docs.get_mut(&id).unwrap();
    let doc = file.document.as_ref().unwrap();
    let path = file.path.clone();
    let version = doc.version;
    let job = rune::Latest::new(s.waker.clone().unwrap());
    job.request(doc.edit.text.clone(), move |text| {
        source::save(&path, version, &text)
    });
    file.saving = Some(job);
    reader.watch.take_if(|w| w.id == id);
}

pub(super) fn poll_saves(s: &mut State, tx: &mut Tx) -> bool {
    let reader = &mut s.workbench.reader;
    let mut changed = false;
    for (id, file) in &mut reader.docs {
        let Some(result) = file.saving.as_ref().and_then(rune::Latest::take) else {
            continue;
        };
        file.saving = None;
        changed = true;
        match result {
            Ok(version) => {
                let doc = file.document.as_mut().unwrap();
                doc.version = version;
                file.baseline = Some(doc.edit.text.clone());
                file.dirty = false;
                file.conflict = None;
                file.confirm_close = false;
                s.git.refresh = true;
                tx.request_poll();
            }
            Err(error) => {
                tracing::warn!(stage = "file-save", tab = *id, "文件保存失败");
                file.conflict = Some(error.clone());
                s.notices.report_from("保存失败", error);
            }
        }
    }
    changed
}

pub(super) fn jump(s: &mut State, id: u64, tx: &mut Tx) {
    let file = tab(s, id);
    let doc = file.document.as_mut().unwrap();
    let line = file.goto.as_ref().unwrap().text.trim().parse::<usize>();
    let Some(line) = line.ok().filter(|n| (1..=doc.lines()).contains(n)) else {
        let lines = doc.lines();
        s.toast(format!("请输入 1 至 {lines} 的行号"));
        return;
    };
    doc.jump(Location {
        start: line,
        end: line,
        column: Some(1),
    });
    file.goto = None;
    tx.focus(format!("source-{id}"), false);
}
