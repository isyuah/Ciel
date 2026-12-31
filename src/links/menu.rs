use super::*;

pub struct LinkMenu {
    point: [f32; 2],
    address: String,
    pub(super) path: Option<PathBuf>,
    selection: Option<String>,
    audio: bool,
    pub(super) image: Option<ImageLoad>,
}
fn quote(s: &mut State, tx: &mut Tx) {
    let selection = s.link_menu.take().unwrap().selection.unwrap();
    s.sessions.current_mut().input.draft.quotes.push(selection);
    s.save_draft(s.sessions.active);
    crate::composer::focus_prompt(s, tx);
}
impl LinkMenu {
    pub fn poll(&mut self) -> bool {
        self.image.as_mut().is_some_and(ImageLoad::poll)
    }
    pub fn file(s: &mut State, path: PathBuf, press: PointerPress) {
        s.link_preview.dismiss();
        s.tip = None;
        s.menu = None;
        s.link_menu = Some(Self {
            point: [press.x, press.y],
            address: String::new(),
            path: Some(path),
            image: None,
            selection: None,
            audio: false,
        });
    }
    pub fn selection(s: &mut State, press: PointerPress, tx: &mut Tx) {
        let Some(text) = tx
            .text_selection()
            .map(|v| v.text().to_owned())
            .filter(|v| !v.is_empty())
        else {
            return;
        };
        s.menu = None;
        s.link_preview.dismiss();
        s.tip = None;
        s.link_menu = Some(Self {
            point: [press.x, press.y],
            address: String::new(),
            path: None,
            image: None,
            selection: Some(text),
            audio: false,
        });
    }
    pub fn audio(s: &mut State, address: &str, p: PointerPress, tx: &mut Tx) {
        Self::show(s, address, p, tx);
        let menu = s.link_menu.as_mut().unwrap();
        menu.audio = true;
        menu.path = crate::audio::path(address);
    }
    pub fn image(
        s: &mut State,
        address: String,
        image: rune::Image,
        press: PointerPress,
        tx: &mut Tx,
    ) {
        let path = Path::new(&address)
            .is_absolute()
            .then(|| PathBuf::from(&address));
        Self::open_menu(s, address, path, Some(image), press, tx);
    }
    pub fn show(s: &mut State, address: &str, press: PointerPress, tx: &mut Tx) {
        let path = match Target::resolve(address, &s.current().workspace.project) {
            Ok(Target::Local(path)) => Some(path),
            _ => None,
        };
        let image = path
            .as_ref()
            .filter(|p| matches!(Attachment::from((*p).clone()), Attachment::Image(_)))
            .map(|p| {
                s.cache.as_ref().unwrap().file_scaled_with_limits(
                    p,
                    4096.,
                    1.,
                    rune::ImageLimits::new(),
                )
            });
        Self::open_menu(s, address.to_owned(), path, image, press, tx);
    }
    fn open_menu(
        s: &mut State,
        address: String,
        path: Option<PathBuf>,
        image: Option<rune::Image>,
        press: PointerPress,
        tx: &mut Tx,
    ) {
        s.menu = None;
        s.link_preview.dismiss();
        s.tip = None;
        s.link_menu = Some(Self {
            point: [press.x, press.y],
            address,
            audio: false,
            image: image.map(ImageLoad::new),
            path,
            selection: tx
                .text_selection()
                .map(|selected| selected.text().to_owned())
                .filter(|v| !v.is_empty()),
        });
    }

    pub fn view(&self, s: &State) -> El {
        let [x, y] = self.point;
        let (label, copy) = match &self.path {
            Some(path) if matches!(Attachment::from(path.clone()), Attachment::Image(_)) => {
                ("预览图片", "复制路径")
            }
            Some(_) => ("打开文件", "复制路径"),
            None if self.image.is_some() => ("预览图片", "复制名称或链接"),
            None if thread_id(&self.address).is_some() => ("跳转到会话", "复制会话链接"),
            None => ("打开链接", "复制链接"),
        };
        let mut panel = ui::floating_panel()
            .key("link-menu")
            .w(if self.audio { 218. } else { 190. })
            .scroll(rune::ScrollSpec::default())
            .padding(6.)
            .gap(2.)
            .hit()
            .anchored_rect_fit([x, y, 0., 0.], Side::Bottom, Align::Start, 3.);
        if self.audio {
            panel = crate::audio::menu(s, panel, &self.address);
        } else if self.address.is_empty() && self.path.is_some() {
            panel = panel.child(
                ui::action(&ic::COPY, "复制路径", false)
                    .key("copy-path")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let path = s.link_menu.take().unwrap().path.unwrap();
                        tx.copy(path.to_string_lossy().into_owned());
                    }),
            );
        } else if !self.address.is_empty() {
            panel = panel
                .child(
                    ui::action(&ic::OPEN_FILE, label, false)
                        .key("open-link")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let menu = s.link_menu.take().unwrap();
                            if let Some(load) = menu.image {
                                s.viewer = Some(Viewer::image(menu.address, load.handle));
                            } else {
                                open(s, &menu.address, tx);
                            }
                        }),
                )
                .child(
                    ui::action(&ic::COPY, copy, false)
                        .key("copy-link")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let menu = s.link_menu.take().unwrap();
                            tx.copy(
                                menu.path
                                    .map_or(menu.address, |p| p.to_string_lossy().into_owned()),
                            );
                        }),
                );
        }
        if let Some(load) = &self.image {
            let pending = load.handle.size().is_none();
            panel = panel
                .child(ui::button("复制图片").disabled(pending).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        let menu = s.link_menu.take().unwrap();
                        tx.copy_image(&menu.image.unwrap().handle);
                    },
                ))
                .child(ui::button("另存为…").disabled(pending).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        let menu = s.link_menu.take().unwrap();
                        let name = Path::new(&menu.address)
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy();
                        crate::media::save_png(s, &name, menu.image.unwrap().handle.pixels(), tx);
                    },
                ));
            if self.path.is_some() {
                panel = panel.child(ui::button("系统默认应用打开").on_press(
                    |s: &mut State, tx: &mut Tx| {
                        if let Err(e) = tx.open_path(s.link_menu.take().unwrap().path.unwrap()) {
                            s.notices.report(e.to_string());
                        }
                    },
                ));
            }
        }
        if let Some(id) = thread_id(&self.address) {
            let id = id.to_owned();
            panel = panel.child(ui::action(&ic::COPY, "复制会话 ID", false).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    s.link_menu = None;
                    tx.copy(id.clone());
                },
            ));
        }
        if self.path.is_some() {
            panel = panel.child(
                ui::action(
                    &ic::FOLDER,
                    if cfg!(windows) {
                        "在资源管理器中显示"
                    } else {
                        "在文件夹中显示"
                    },
                    false,
                )
                .on_press(|s: &mut State, tx: &mut Tx| {
                    let path = s.link_menu.take().unwrap().path.unwrap();
                    if let Err(err) = tx.reveal_path(path) {
                        s.notices.report(err.to_string());
                    }
                }),
            );
        }
        if let Some(path) = &self.path
            && !self.audio
            && self.image.is_none()
            && path.is_file()
        {
            if self.address.is_empty() {
                panel = panel.child(ui::action(&ic::FILE_DOCUMENT, "预览文件", false).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        let path = s.link_menu.take().unwrap().path.unwrap();
                        open_local(s, path, None, tx);
                    },
                ));
            }
            panel = panel.child(
                ui::action(&ic::OPEN_FILE, "在外部编辑器打开", false).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        let menu = s.link_menu.take().unwrap();
                        let location = split_location(menu.address.trim()).1;
                        external(s, &menu.path.unwrap(), location, tx);
                    },
                ),
            );
        }
        if self.selection.is_some() {
            panel = panel
                .child(ui::action(&ic::COPY, "复制所选文本", false).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        tx.copy(s.link_menu.take().unwrap().selection.unwrap());
                    },
                ))
                .child(
                    ui::action(&ic::PENCIL_LINE, "引用到输入框", false)
                        .key("quote-selection")
                        .on_press(quote),
                );
        }
        panel
    }
}

// A decode can finish after the virtual list has already cached the row's measured height.
// Invalidate just that message, and discard requests for superseded history generations.
