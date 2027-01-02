use crate::{State, ui};
use rune::{
    El, Latest,
    login_item::{self, LoginItemOptions, LoginItemStatus as Status},
};

#[derive(Default)]
pub(super) struct Startup {
    status: Option<Status>,
    job: Option<Latest<Result<Status, login_item::LoginItemError>>>,
    visible: bool,
}
fn request(s: &mut State, enabled: Option<bool>) {
    let job = Latest::new(s.waker.clone().unwrap());
    job.request(enabled, |enabled| {
        let options = LoginItemOptions::new()
            .app_id(super::APP_ID)
            .display_name("Ciel");
        match enabled {
            None => Ok(login_item::status_with(&options)),
            Some(enabled) => login_item::set_enabled_with(enabled, &options),
        }
    });
    s.desktop.startup.job = Some(job);
}
pub(super) fn poll(s: &mut State) -> bool {
    let visible = s.settings
        && s.panel.includes(crate::config::Tab::General)
        && s.desktop.focused != Some(false);
    let startup = &mut s.desktop.startup;
    let opened = visible && !startup.visible;
    startup.visible = visible;
    if let Some(result) = startup.job.as_ref().and_then(Latest::take) {
        startup.job = None;
        match result {
            Ok(status) => startup.status = Some(status),
            Err(error) => {
                tracing::warn!(stage="login_item",%error,"更新开机启动项失败");
                s.notices.report(format!("更新开机启动项失败，{error}"));
            }
        }
        return true;
    }
    if opened && startup.job.is_none() {
        request(s, None);
        return true;
    }
    false
}
pub(super) fn view(s: &State) -> El {
    let startup = &s.desktop.startup;
    let enabled = startup.status == Some(Status::Enabled);
    let locked = startup.job.is_some()
        || matches!(
            startup.status,
            None | Some(Status::Unsupported | Status::NotFound)
        );
    let title = match startup.status {
        Some(Status::RequiresApproval) => "开机自启（请在系统启动项中允许）",
        Some(Status::NotFound) => "开机自启（需安装应用）",
        Some(Status::Unsupported) => "开机自启（系统暂不支持）",
        _ => "开机自启",
    };
    ui::kv_row(
        title,
        ui::toggle(enabled, locked)
            .label("开机自启")
            .key("desktop-startup")
            .on_press(move |s: &mut State| request(s, Some(!enabled))),
    )
}
