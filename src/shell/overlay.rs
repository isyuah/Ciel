use super::menu::overlay;
use super::*;

pub(super) fn layers(s: &State, cx: &mut Cx<State>, mut root: El) -> El {
    if let Some(menu) = s.menu {
        if menu == Menu::Sidebar && s.nav.flyout_open() {
            root = root.child(sidebar::flyout(s, cx.window_size()).key("menu-ProjectBrowser"));
        }
        let mut panel = overlay(s, menu, cx.is_reduced_motion(), cx.window_size())
            .key(format!("menu-{menu:?}"));
        if matches!(
            menu,
            Menu::QuickOpen
                | Menu::Palette
                | Menu::Revert(_)
                | Menu::Resend(..)
                | Menu::Export(_)
                | Menu::Hub
        ) {
            root = root.child(
                el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
                    .hit()
                    .fill(if matches!(menu, Menu::QuickOpen | Menu::Palette) {
                        modal_scrim(true)
                    } else {
                        Color::TRANSPARENT
                    })
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        if s.menu == Some(Menu::Palette) {
                            s.close_palette(tx);
                        } else {
                            s.menu = None;
                            crate::composer::focus_prompt(s, tx);
                        }
                    }),
            );
        } else if !matches!(menu, Menu::Commands | Menu::Files | Menu::Skills) {
            panel = panel
                .modal(true, |s: &mut State| s.menu = None)
                .modal_escape_dismiss(false)
                .modal_primary_repost(true)
                .modal_secondary_repost(true)
                .modal_wheel_through(true);
            if matches!(menu, Menu::Permission | Menu::Model) {
                panel = panel.modal_accessory("prompt");
            }
        }
        root = root.child(panel);
    }
    if let Some(panel) = crate::app::shortcuts::switcher(s) {
        root = root.child(panel);
    }
    if let Some(v) = &s.viewer {
        root = root.child(attachments::viewer(
            v,
            s.cache.as_ref().unwrap(),
            cx.window_size(),
            cx.env().scale,
        ));
    }
    if let Some(menu) = &s.link_menu {
        root = root.child(
            reveal(menu.view(s), Side::Bottom)
                .key("link-menu")
                .modal(true, |s: &mut State| s.link_menu = None)
                .modal_escape_dismiss(false)
                .modal_primary_repost(true)
                .modal_secondary_repost(true)
                .modal_wheel_through(true),
        );
    }
    if !crate::link_preview::blocked(s)
        && let Some(card) = s
            .tip
            .as_ref()
            .and_then(|tip| tip.card(s))
            .or_else(|| crate::link_preview::view(s))
    {
        root = root.child(card);
    }
    if let Some(dialog) = crate::desktop::tray::dialog(s) {
        return root.child(dialog);
    }
    if s.updater.open {
        return root.child(crate::update::dialog(s, cx.window_size()));
    }
    if s.settings
        || s.active_task().is_some()
        || s.viewer.is_some()
        || s.nav.deleting(s.sessions.active)
    {
        root
    } else {
        composer::drop_target(
            s,
            root,
            if s.sidebar_visible() {
                sidebar::width(s)
            } else {
                0.
            },
            sidebar::open,
        )
    }
}
