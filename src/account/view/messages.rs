use super::*;

pub(super) fn messages(s: &State) -> El {
    let Some(messages) = &s.account.messages else {
        return section_card()
            .child(label("工作区消息", 13.5, 590.))
            .child(fail(s, Op::Messages).unwrap_or_else(|| detail("正在读取工作区公告…")));
    };
    let mut body = section_card().child(
        row()
            .w_full()
            .center_y()
            .child(label("工作区消息", 13.5, 590.).grow(1.))
            .children(
                (!messages.messages.is_empty())
                    .then(|| badge(format!("{} 条", messages.messages.len()), Tone::Accent)),
            ),
    );
    body = body.children(fail(s, Op::Messages));
    if !messages.feature_enabled && messages.messages.is_empty() {
        return body.child(detail("此账户当前没有工作区公告服务。"));
    }
    if messages.messages.is_empty() {
        return body.child(detail("目前没有需要处理的工作区消息。"));
    }
    for message in &messages.messages {
        let is_headline = message.message_type == "headline";
        body = body.child(
            col()
                .w_full()
                .gap(6.)
                .radius(10.)
                .fill(if is_headline {
                    Tone::Accent.colors().0
                } else if is_solid() {
                    Color::srgba(0x151515ff)
                } else {
                    Color::BLACK.alpha(0.22)
                })
                .border(
                    0.8,
                    if is_headline {
                        Tone::Accent.colors().1
                    } else {
                        Color::WHITE.alpha(0.07)
                    },
                )
                .padding(10.)
                .child(badge(
                    if is_headline {
                        "工作区提醒"
                    } else {
                        "工作区公告"
                    },
                    if is_headline {
                        Tone::Accent
                    } else {
                        Tone::Neutral
                    },
                ))
                .child(
                    label(&message.message_body, 13., 470.)
                        .wrap_anywhere()
                        .selectable(true),
                ),
        );
    }
    body
}
