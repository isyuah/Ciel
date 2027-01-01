use super::*;

pub(super) fn rows(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    if matches("桌面 通知 任务栏 提示音 事项到期提醒") {
        rows.push(crate::desktop::settings(s));
    }
    if matches("昵称") {
        rows.push(field(
            "昵称",
            editor(&s.prefs.nickname, "nickname", Menu::Nickname),
        ));
    }
    if matches("头像") {
        rows.push(field(
            "头像",
            option("选择图片").on_press(|_: &mut State, tx: &mut Tx| {
                tx.open_file(
                    FileDialogOptions::new().filter("头像", wallpaper::PICTURES),
                    |s: &mut State, result, _| match result {
                        Ok(Some(path)) => {
                            s.prefs.avatar = path.display().to_string();
                            s.save_prefs();
                        }
                        Ok(None) => (),
                        Err(e) => s.notices.report(e.to_string()),
                    },
                )
            }),
        ));
    }
}
