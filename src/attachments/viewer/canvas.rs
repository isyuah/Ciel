use super::*;
use rune::{Cursor, Shape};

fn layers(mut content: El, editor: &Editor, bounds: Point, scale: f32) -> El {
    let ink = Color::srgba(markup::INK);
    let mut shape = Shape::new();
    let caption = |[x, y]: Point, size, body: &str| {
        label(body.to_owned(), size, 650.)
            .absolute(x, y)
            .color(ink)
            .single_line()
    };
    for (index, edit) in editor.layers().enumerate() {
        match edit {
            Edit::Stroke { points, width } => shape = shape.stroke(points.clone(), *width, ink),
            Edit::Text { at, size, body } => {
                content = content.child(caption(*at, *size, body).key(format!("caption-{index}")))
            }
            Edit::Crop(_) | Edit::Erase(_) => (),
        }
    }
    content = content.child(
        el().key("ink")
            .absolute(0., 0.)
            .size(bounds[0], bounds[1])
            .shape(shape),
    );
    if let Some(note) = &editor.caption {
        let text = if note.text.text.is_empty() {
            "│"
        } else {
            &note.text.text
        };
        content = content.child(caption(note.at, note.size, text).key("caption-live"));
    }
    if let Some(region) = editor.region() {
        let [[x, y], _, [right, bottom], _] = region.corners();
        let (w, h) = (right - x, bottom - y);
        for (i, [left, top, width, height]) in [
            [0., 0., bounds[0], y],
            [0., bottom, bounds[0], bounds[1] - bottom],
            [0., y, x, h],
            [right, y, bounds[0] - right, h],
        ]
        .into_iter()
        .enumerate()
        {
            content = content.child(
                el().key(format!("shade-{i}"))
                    .absolute(left, top)
                    .size(width.max(0.), height.max(0.))
                    .fill(modal_scrim(false)),
            );
        }
        content = content.child(
            el().key("crop-frame")
                .absolute(x, y)
                .size(w, h)
                .border(1.5 / scale, Color::WHITE),
        );
        if editor.tool == editing::Tool::Crop {
            let side = 8. / scale;
            for (i, [x, y]) in region.corners().into_iter().enumerate() {
                content = content.child(
                    el().key(format!("handle-{i}"))
                        .absolute(x - side / 2., y - side / 2.)
                        .size(side, side)
                        .radius(2. / scale)
                        .fill(Color::WHITE)
                        .border(1. / scale, muted()),
                );
            }
        }
    }
    content
}

pub(super) fn picture(
    v: &Viewer,
    cache: &ImageCache,
    size: [f32; 2],
    scale: f32,
) -> (El, Option<Rc<String>>) {
    match &v.pictures {
        Pictures::Mermaid(diagram) => {
            let canvas = if let Some(drawing) =
                rune_kit::mermaid::drawing(&diagram.source, &diagram.style, diagram.width)
            {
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
            (canvas, Some(diagram.svg()))
        }
        _ => {
            let image = v.display(cache, size, scale);
            let canvas = if let Some(original) = image.intrinsic_size() {
                let content = el()
                    .hit()
                    .clip_soft(0.)
                    .pixels_fit(image.pixels(), SurfaceFit::Fit);
                let content = layers(content, &v.editor, original, v.zoom.scale());
                let mut pane = rune_kit::Canvas::new(
                    |s: &mut State| &mut s.viewer.as_mut().unwrap().zoom,
                    original,
                    content,
                )
                .key("image-canvas")
                .label(v.name.clone())
                .min_scale(0.01)
                .max_scale(16.)
                .build(&v.zoom, size);
                if v.editor.tool != editing::Tool::Pan {
                    pane = pane.cursor(Cursor::Crosshair).on_drag(editing::drag);
                } else if !v.editor.changed
                    && v.editor.prompt.text.is_empty()
                    && v.pending.is_none()
                {
                    pane = pane.on_background_press(State::close_viewer);
                }
                pane.on_secondary_press(|s: &mut State, p, tx| {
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
