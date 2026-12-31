use super::*;
use rune::text::{SystemFontStyle, SystemTextEngine};
use rune_svg::{
    Cap, Command, Join, Mask, Pixmap, Point as Vertex, blit::pixmap::premul_rgba,
    path_stroke::Stroke,
};

pub(crate) const INK: u32 = 0xff473eff;

fn paint(target: &mut Pixmap, x: i32, y: i32, width: u32, coverage: &[u8]) {
    let [r, g, b, _] = INK.to_be_bytes();
    for (i, &alpha) in coverage.iter().enumerate() {
        if alpha != 0 {
            let px = x + (i as u32 % width) as i32;
            let py = y + (i as u32 / width) as i32;
            target.blend_pixel_over(px as u32, py as u32, premul_rgba(r, g, b, alpha));
        }
    }
}

fn overlay(target: &mut Pixmap, drawing: &Drawing, crop: Region) -> Result<(), String> {
    let mut engine = None;
    for (_, edit) in drawing.layers() {
        match edit {
            Edit::Crop(_) | Edit::Erase(_) => unreachable!(),
            Edit::Stroke { points, width } => {
                let commands: Vec<_> = points
                    .iter()
                    .enumerate()
                    .map(|(i, &[x, y])| {
                        let point = Vertex::new(x, y);
                        if i == 0 {
                            Command::MoveTo(point)
                        } else {
                            Command::LineTo(point)
                        }
                    })
                    .collect();
                let stroke = Stroke {
                    width: *width,
                    cap: Cap::Round,
                    join: Join::Round,
                    ..Default::default()
                };
                let (alpha, pos) = Mask::new(&commands).style(stroke).render();
                if alpha.is_empty() {
                    return Err("无法绘制笔迹，请缩短笔迹后重试".into());
                }
                paint(
                    target,
                    pos.left - crop.x as i32,
                    pos.top - crop.y as i32,
                    pos.width,
                    &alpha,
                );
            }
            Edit::Text {
                at: [x, y],
                size,
                body,
            } => {
                if engine.is_none() {
                    engine = SystemTextEngine::new();
                }
                let fonts = engine.as_mut().ok_or("无法加载系统字体")?;
                let style = SystemFontStyle::new(*size).with_weight(650);
                let line = fonts.shape_line(body, style).ok_or("无法排版批注文字")?;
                for glyph in line.glyphs {
                    let mask = fonts
                        .rasterize_placement(&glyph, *size)
                        .ok_or("无法绘制批注文字")?;
                    paint(
                        target,
                        (x + glyph.x).round() as i32 + mask.left - crop.x as i32,
                        (y + glyph.y).round() as i32 - mask.top - crop.y as i32,
                        mask.width,
                        &mask.pixels,
                    );
                }
            }
        }
    }
    Ok(())
}

fn png(w: u32, h: u32, bytes: &[u8]) -> Result<Arc<[u8]>, String> {
    rune::encode_png_rgba8(w, h, bytes)
        .map(Into::into)
        .map_err(|e| format!("图片编码失败，{e}"))
}

impl Drawing {
    pub fn render(
        self,
        name: String,
        image: Image,
        source: Option<Arc<[u8]>>,
        bounds: [u32; 2],
    ) -> Result<Attachment, String> {
        let (w, h, rgba) = image.to_rgba().ok_or("无法读取原图像素")?;
        if self.modified() && [w, h] != bounds {
            return Err("原图尺寸与预览不一致，请重新打开图片".into());
        }
        let original = match source {
            Some(bytes) => bytes,
            None => png(w, h, &rgba)?,
        };
        if !self.modified() {
            return Ok(Attachment::Clipboard {
                name,
                bytes: original,
            });
        }
        let crop = self.region().unwrap_or(Region {
            x: 0,
            y: 0,
            width: w,
            height: h,
        });
        if crop.x.checked_add(crop.width).is_none_or(|right| right > w)
            || crop
                .y
                .checked_add(crop.height)
                .is_none_or(|bottom| bottom > h)
        {
            return Err("图片尺寸已变化，请重新框选".into());
        }
        let mut data = if self.region().is_some() {
            let mut data = Vec::with_capacity((crop.width * crop.height * 4) as usize);
            for y in crop.y..crop.y + crop.height {
                let start = ((y * w + crop.x) * 4) as usize;
                data.extend_from_slice(&rgba[start..start + crop.width as usize * 4]);
            }
            data
        } else {
            rgba
        };
        if self.layers().next().is_some() {
            let mut target = Pixmap::from_straight_rgba(crop.width, crop.height, &data)
                .ok_or("图片太大，无法绘制批注")?;
            drop(data);
            overlay(&mut target, &self, crop)?;
            data = target.into_straight_rgba();
        }
        let output = png(crop.width, crop.height, &data)?;
        Ok(Attachment::Annotated(Arc::new(Annotated {
            name,
            original,
            output,
            drawing: self,
        })))
    }
}
