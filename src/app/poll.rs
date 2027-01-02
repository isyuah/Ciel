#[cfg(feature = "memory-profile")]
use crate::memory_profile;
use crate::{
    Menu, State, account, composer, config, desktop, git, hub, link_preview, links, magpie, queue,
    requests, search, sidebar, timeline, update, wallpaper,
};
use rune::Tx;

impl State {
    pub(crate) fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = queue::expire(self, now, tx);
        if self.settings
            && (self.panel.tab == crate::config::Tab::Diagnostics
                || !self.panel.search.text.is_empty())
        {
            let revision = crate::logging::revision();
            changed |= self.panel.log_revision != revision;
            self.panel.log_revision = revision;
        }
        changed |= self.notices.poll(now, tx);
        #[cfg(feature = "memory-profile")]
        memory_profile::sample();
        changed |= self.poll_appearance(tx);
        self.rail.follow(tx);
        changed |= self.copies.poll(now, tx);
        changed |= sidebar::poll(self, tx);
        changed |= crate::palette::poll(self, tx);
        changed |= super::shortcuts::poll_switcher(self, tx);
        changed |= crate::auto_title::poll(self, now, tx);
        changed |= composer::poll(self, tx);
        changed |= self.stress && timeline::replay(self, now, tx);
        changed |= self.menu == Some(Menu::Model) && self.picker.motion.tick(tx);
        changed |= self.poll_drafts(now, tx);
        changed |= config::poll_file(self, tx);
        changed |= config::poll_catalog(self);
        changed |= self.audio.poll(tx);
        changed |= self.inline_images.poll(&mut self.sessions);
        changed |= self.poll_viewer(tx);
        changed |= self.link_menu.as_mut().is_some_and(links::LinkMenu::poll);
        changed |= self.poll_server(tx);
        let active = self.sessions.active;
        let chat = &mut self.sessions[active];
        if let Some(turn) = &chat.turn_state.id {
            changed |= chat
                .history
                .poll_thoughts(turn, std::time::Instant::now(), tx);
        }
        changed |= sidebar::poll_tasks(self, tx);
        changed |= crate::workbench::poll(self, tx);
        changed |= magpie::poll(self, now, tx);
        changed |= timeline::poll(self, tx);
        changed |= search::poll(self, tx);
        changed |= git::poll(self, tx);
        changed |= requests::poll(self, tx);
        changed |= hub::poll(self, tx);
        changed |= account::poll(self, tx);
        changed |= desktop::poll(self, tx);
        changed |= update::poll(self, now, tx);

        changed |= link_preview::poll(self, now, tx);
        changed
    }
    fn poll_appearance(&mut self, tx: &mut Tx) -> bool {
        let previews = self.poll_font_previews(tx);
        let fonts = self.apply_fonts;
        if fonts {
            self.prefs.apply(tx);
            self.apply_fonts = false;
        }
        let visible = tx.window_visible() && self.desktop.tray.visible();
        let changed = match self.wallpaper.poll(visible, self.waker.as_ref()) {
            Ok(changed) => changed,
            Err(e) => {
                self.notices.report(format!("壁纸加载失败，{e}"));
                if self.wallpaper.appearance.background == wallpaper::Background::Wallpaper
                    && self.wallpaper.empty()
                {
                    self.wallpaper.clear();
                }
                true
            }
        };
        if changed && self.save_after_load && !self.wallpaper.loading() {
            self.save_after_load = false;
            self.save();
        }
        changed || fonts || previews
    }
}
