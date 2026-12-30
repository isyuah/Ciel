use super::*;

pub(super) fn picture(
    v: &Viewer,
    cache: &ImageCache,
    size: [f32; 2],
    scale: f32,
) -> (El, Option<Rc<String>>) {
    match &v.pictures {
        Pictures::Mermaid(Mermaid {
            source,
            style,
            width,
            svg,
        }) => {
            let canvas = if let Some(drawing) = rune_kit::mermaid::drawing(source, style, *width) {
                let content = el()
                    .key("mermaid-fullscreen")
                    .hit()
                    .size(drawing.size[0], drawing.size[1])
                    .clip_rounded(12.)
                    .fill(drawing.surface)
                    .child(drawing.el);
                rune_kit::Canvas::new(
                    |s: &mut State| &mut s.viewer.as_mut().unwrap().zoom,
                    drawing.size,
                    content,
                )
                .key("image-canvas")
                .label(v.name.clone())
                .max_scale(16.)
                .build(&v.zoom, size)
                .on_background_press(State::close_viewer)
            } else {
                el().w_full()
                    .grow(1.)
                    .center()
                    .child(label("图表无法渲染", 14., 500.))
            };
            (canvas, Some(svg.clone()))
        }
        _ => {
            let image = v.display(cache, size, scale);
            let canvas = if let Some(original) = image.intrinsic_size() {
                let content = el().hit().pixels_fit(image.pixels(), SurfaceFit::Fit);
                rune_kit::Canvas::new(
                    |s: &mut State| &mut s.viewer.as_mut().unwrap().zoom,
                    original,
                    content,
                )
                .key("image-canvas")
                .label(v.name.clone())
                .max_scale(16.)
                .build(&v.zoom, size)
                .on_background_press(State::close_viewer)
                .on_secondary_press(|s: &mut State, p, tx| {
                    let v = s.viewer.as_ref().unwrap();
                    crate::links::LinkMenu::image(
                        s,
                        v.name.clone(),
                        v.export(s.cache.as_ref().unwrap()),
                        p,
                        tx,
                    );
                })
            } else {
                el().w_full().grow(1.).center().child(label(
                    if image.error().is_some() {
                        "图片无法读取"
                    } else {
                        "正在加载图片…"
                    },
                    14.,
                    500.,
                ))
            };
            (canvas, None)
        }
    }
}
