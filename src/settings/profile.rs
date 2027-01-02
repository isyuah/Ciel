use super::*;
use rune::{SurfaceFit, el};
use std::path::Path;

fn avatar_preview(s: &State) -> El {
    let base = el()
        .size(36., 36.)
        .radius(18.)
        .clip_rounded(18.)
        .fill(Color::WHITE.alpha(0.12))
        .border(1., Color::WHITE.alpha(0.18))
        .center();
    if !s.prefs.avatar.is_empty()
        && let Some(cache) = s.cache.as_ref()
    {
        return base.pixels_fit(
            cache.file_scaled(&s.prefs.avatar, 72., 1.).pixels(),
            SurfaceFit::Fill,
        );
    }
    let initial = s
        .prefs
        .name()
        .chars()
        .next()
        .unwrap_or('C')
        .to_uppercase()
        .to_string();
    base.child(label(initial, 15., 640.).color(Color::WHITE.alpha(0.9)))
}

pub(super) fn rows(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let show_nickname = matches("个人资料 昵称 nickname profile");
    let show_avatar = matches("个人资料 头像 avatar profile");
    if !show_nickname && !show_avatar {
        return;
    }
    let mut card = section_card()
        .key("profile-section")
        .child(label("个人资料", 14.5, 610.));
    if show_nickname {
        card = card.child(field(
            "昵称",
            editor(&s.prefs.nickname, "nickname", Menu::Nickname),
        ));
    }
    if show_avatar {
        let has_avatar = !s.prefs.avatar.is_empty();
        let file_name = if has_avatar {
            Path::new(&s.prefs.avatar)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| s.prefs.avatar.clone())
        } else {
            "未设置自定义头像".into()
        };
        let mut actions = row().center_y().gap(6.).child(
            secondary("选择图片")
                .h(30.)
                .px(11.)
                .key("profile-choose-avatar")
                .on_press(|_: &mut State, tx: &mut Tx| {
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
        );
        if has_avatar {
            actions = actions.child(
                ghost("清除头像")
                    .h(30.)
                    .px(10.)
                    .key("profile-clear-avatar")
                    .on_press(|s: &mut State| {
                        s.prefs.avatar.clear();
                        s.save_prefs();
                    }),
            );
        }
        card = card.child(
            row()
                .key("profile-avatar-row")
                .w_full()
                .center_y()
                .gap(12.)
                .min_h(44.)
                .child(avatar_preview(s))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .gap(2.)
                        .child(label("头像", 14., 520.))
                        .child(
                            label(file_name, 12., 460.)
                                .color(Color::WHITE.alpha(0.56))
                                .truncate(),
                        ),
                )
                .child(actions),
        );
    }
    rows.push(card);
}
