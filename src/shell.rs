mod conversation;
mod menu;
mod notification;
mod overlay;
mod titlebar;
use crate::ui::*;
use crate::{
    State, attachments, chat::Request, composer, config::Tab, settings, sidebar, timeline,
};
use conversation::conversation;
pub use menu::{Menu, open_folder};
pub(crate) use notification::{Notifications, settings_connection};
use rune::tok::motion;
use rune::{Align, Color, Cx, El, FileDialogOptions, Side, TextStyle, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;
use titlebar::titlebar;
impl State {
    pub(crate) fn sidebar_visible(&self) -> bool {
        self.workbench.sidebar_overlay.unwrap_or(self.sidebar)
    }
    pub(crate) fn toggle_sidebar(&mut self) {
        let visible = self
            .workbench
            .sidebar_overlay
            .as_mut()
            .unwrap_or(&mut self.sidebar);
        *visible = !*visible;
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    crate::ui::begin_frame(s, cx);
    let solid = is_solid();
    // On Windows 11, own_frame(true) provides native DWM rounded corners on an opaque swapchain.
    let radius = if !cfg!(target_os = "linux") || cx.is_maximized() {
        0.
    } else {
        11.
    };
    let mut workspace = row()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .shrink()
        .px(6.)
        .pb(6.)
        .gap(6.);
    if s.settings {
        workspace = workspace.child(settings::tabs(s)).child(settings::view(s));
    } else {
        let size = cx.window_size();
        let dock = crate::git::dock_width(s, size.0);
        let remaining = size.0 - dock.map_or(0., |width| width + 6.);
        let layout = crate::workbench::Layout::new(s, (remaining, size.1));
        let (right, bottom) = layout.occupied();
        let compact = layout.compact || dock.is_some() && remaining - sidebar::width(s) < 470.;
        let left = if s.sidebar && !compact {
            sidebar::width(s)
        } else {
            0.
        };
        let width = (remaining - 78. - left - right).min(match s.prefs.reading_width {
            0 => 788.,
            1 => 1080.,
            _ => f32::MAX,
        });
        let scale = cx.env().scale;
        if compact {
            workspace = workspace.child(
                el().key("compact-sidebar")
                    .w(0.)
                    .on_mount(|s: &mut State, _| s.workbench.sidebar_overlay = Some(false))
                    .on_unmount(|s: &mut State, _| s.workbench.sidebar_overlay = None),
            );
        } else {
            workspace = workspace.child(sidebar::view(s));
        }
        if remaining > 0. {
            workspace = workspace
                .child(layout.build(s, scale, || conversation(s, width, size.1 - bottom, scale)));
        }
        if let Some(extent) = dock {
            workspace = workspace.child(crate::git::view(s, extent).key("git-dock"));
        }
        if compact && s.workbench.sidebar_overlay == Some(true) {
            workspace = workspace
                .child(
                    el().key("sidebar-scrim")
                        .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                        .hit()
                        .fill(modal_scrim(true))
                        .on_press(State::toggle_sidebar),
                )
                .child(sidebar::view(s).pin(Some(6.), Some(0.), None, Some(6.)));
        }
    }
    let mut root = col()
        .w_full()
        .h_full()
        .radius(radius)
        .clip_rounded(radius)
        .fill(if solid {
            pair(0x0c0c0cff, 0xeeeeeeff)
        } else {
            glass_fill(1.)
        })
        .child(s.wallpaper.view(s.sidebar_visible() || s.settings))
        .child(titlebar(s, cx))
        .child(workspace);
    if let Some(notice) = notification::view(s, cx) {
        root = root.child(notice);
    }
    overlay::layers(s, cx, root)
}
#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn open_menu_reposts_clicks_to_other_controls_and_toggles_own_trigger() {
        let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
        rt.frame(0.05);

        rt.click("top-File");
        rt.frame(0.05);
        assert_eq!(rt.state.menu, Some(Menu::File));

        // Clicking another top menu button switches directly in a single click.
        rt.click("top-Edit");
        rt.frame(0.05);
        assert_eq!(rt.state.menu, Some(Menu::Edit));

        // Clicking the currently open menu's own trigger dismisses it without reopening.
        rt.click("top-Edit");
        rt.frame(0.05);
        assert_eq!(rt.state.menu, None);
    }
}
