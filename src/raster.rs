//! Draws egui's triangles straight into the window's pixels with the CPU.
//!
//! A fresh Windows often has no graphics driver, and drawing through its software graphics
//! layer took about 150 ms per frame in testing. This takes one or two.

use egui::{
    TextureId,
    epaint::{ClippedPrimitive, ImageData, Primitive, textures::TexturesDelta},
};
use std::collections::HashMap;

/// The blurred artwork behind glass controls, as big as the window.
pub const BACKDROP: TextureId = TextureId::User(1);

#[derive(Default)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}

impl Image {
    /// The colour between pixels, so icons and glass stay smooth at any position.
    #[inline]
    fn between(&self, u: f32, v: f32) -> [u8; 4] {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (((x - x0 as f32) * 256.0) as u32, ((y - y0 as f32) * 256.0) as u32);
        let at = |x: usize, y: usize| self.px[y * self.w + x];
        let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        std::array::from_fn(|k| {
            let top = a[k] as u32 * (256 - fx) + b[k] as u32 * fx;
            let low = c[k] as u32 * (256 - fx) + d[k] as u32 * fx;
            ((top * (256 - fy) + low * fy + (1 << 15)) >> 16) as u8
        })
    }
}

/// egui's font texture, the app icons and the backdrop.
#[derive(Default)]
pub struct Textures {
    font: Image,
    rest: HashMap<TextureId, Image>,
    /// One pixel for every pixel of the window.
    pub backdrop: Vec<u32>,
}

impl Textures {
    pub fn update(&mut self, delta: &TexturesDelta) {
        for (id, parts) in &delta.set {
            let to = if *id == TextureId::default() { &mut self.font } else { self.rest.entry(*id).or_default() };
            for part in parts {
                let ImageData::Color(image) = &part.image;
                let [w, h] = [image.width(), image.height()];
                if part.pos.is_none() {
                    *to = Image { w, h, px: vec![[0; 4]; w * h] };
                }
                let [x0, y0] = part.pos.unwrap_or([0, 0]);
                for (y, row) in image.pixels().chunks_exact(w).enumerate() {
                    let start = (y0 + y) * to.w + x0;
                    for (to, from) in to.px[start..start + w].iter_mut().zip(row) {
                        *to = from.to_array();
                    }
                }
            }
        }
        for id in &delta.free {
            self.rest.remove(id);
        }
    }
}

/// `src` has its alpha already multiplied in, as egui's colours do.
#[inline]
fn blend(dst: &mut u32, src: [u32; 4]) {
    let keep = 255 - src[3];
    let part = |shift: u32, s: u32| {
        let d = *dst >> shift & 255;
        (s + (d * keep + 127) / 255).min(255) << shift
    };
    *dst = part(16, src[0]) | part(8, src[1]) | part(0, src[2]);
}

pub fn draw(out: &mut [u32], w: usize, h: usize, scale: f32, textures: &Textures, shapes: &[ClippedPrimitive]) {
    for shape in shapes {
        let Primitive::Mesh(mesh) = &shape.primitive else { continue };
        let letters = mesh.texture_id == TextureId::default();
        let behind = mesh.texture_id == BACKDROP;
        let Some(texture) = (if letters || behind { Some(&textures.font) } else { textures.rest.get(&mesh.texture_id) }) else { continue };
        let clip = shape.clip_rect;
        let x_min = (clip.min.x * scale).round().max(0.0);
        let y_min = (clip.min.y * scale).round().max(0.0) as i32;
        let x_max = (clip.max.x * scale).round().min(w as f32);
        let y_max = (clip.max.y * scale).round().min(h as f32) as i32;
        if x_min >= x_max || y_min >= y_max {
            continue;
        }
        for triangle in mesh.indices.chunks_exact(3) {
            let [a, mut b, mut c] = [0, 1, 2].map(|i| {
                let mut v = mesh.vertices[triangle[i] as usize];
                v.pos = (v.pos.to_vec2() * scale).to_pos2();
                v
            });
            let mut area = (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y) - (b.pos.y - a.pos.y) * (c.pos.x - a.pos.x);
            if area == 0.0 {
                continue;
            }
            if area < 0.0 {
                std::mem::swap(&mut b, &mut c);
                area = -area;
            }
            let top = (a.pos.y.min(b.pos.y).min(c.pos.y).floor() as i32).max(y_min);
            let bottom = (a.pos.y.max(b.pos.y).max(c.pos.y).ceil() as i32).min(y_max);
            let one_colour = a.color == b.color && a.color == c.color;
            if one_colour && a.color.a() == 0 {
                continue;
            }
            let filled = letters && a.uv == b.uv && a.uv == c.uv;
            let plain = filled && one_colour;
            // Glass that doesn't bend what's behind it is a straight copy.
            let straight = |v: &egui::epaint::Vertex| (v.uv.x * w as f32 - v.pos.x).abs() + (v.uv.y * h as f32 - v.pos.y).abs() < 1.0;
            let copied = behind && one_colour && a.color.a() == 255 && [&a, &b, &c].into_iter().all(straight);
            let edges = [(b.pos, c.pos), (c.pos, a.pos), (a.pos, b.pos)];
            let inv = 1.0 / area;
            // How much each corner's weight changes per pixel to the right.
            let (step_a, step_b) = (-(c.pos.y - b.pos.y) * inv, -(a.pos.y - c.pos.y) * inv);
            let [ca, cb, cc] = [a, b, c].map(|v| v.color.to_array().map(|x| x as f32));

            for y in top..bottom {
                let py = y as f32 + 0.5;
                let (mut from, mut to) = (x_min, x_max);
                // A pixel on an edge shared by two triangles belongs to exactly one of them. Drawn
                // twice it would show as a brighter line, drawn never as a gap. So both sides
                // work out the crossing from the same end and round it the same way.
                for (p, q) in edges {
                    if p.y == q.y {
                        let inside = if q.x > p.x { py >= p.y } else { py < p.y };
                        if !inside {
                            to = from;
                        }
                        continue;
                    }
                    let (up, down) = if p.y < q.y { (p, q) } else { (q, p) };
                    let cross = (up.x + (down.x - up.x) * (py - up.y) / (down.y - up.y) - 0.5).ceil();
                    if q.y > p.y {
                        to = to.min(cross);
                    } else {
                        from = from.max(cross);
                    }
                }
                if from >= to {
                    continue;
                }
                let line = y as usize * w;
                let row = &mut out[line + from as usize..line + to as usize];
                if plain {
                    let [r, g, b, alpha] = a.color.to_array().map(u32::from);
                    if alpha == 255 {
                        row.fill(r << 16 | g << 8 | b);
                    } else {
                        row.iter_mut().for_each(|p| blend(p, [r, g, b, alpha]));
                    }
                    continue;
                }
                if copied {
                    row.copy_from_slice(&textures.backdrop[line + from as usize..line + to as usize]);
                    continue;
                }
                let px = from + 0.5;
                let mut wa = ((c.pos.x - b.pos.x) * (py - b.pos.y) - (c.pos.y - b.pos.y) * (px - b.pos.x)) * inv;
                let mut wb = ((a.pos.x - c.pos.x) * (py - c.pos.y) - (a.pos.y - c.pos.y) * (px - c.pos.x)) * inv;
                if filled {
                    // Only the colour changes along the row, by the same step each pixel.
                    let mut now: [f32; 4] = std::array::from_fn(|k| ca[k] * wa + cb[k] * wb + cc[k] * (1.0 - wa - wb) + 0.5);
                    let step: [f32; 4] = std::array::from_fn(|k| (ca[k] - cc[k]) * step_a + (cb[k] - cc[k]) * step_b);
                    for p in row {
                        blend(p, now.map(|v| v as u32));
                        now = std::array::from_fn(|k| now[k] + step[k]);
                    }
                    continue;
                }
                for p in row {
                    let wc = 1.0 - wa - wb;
                    let u = a.uv.x * wa + b.uv.x * wb + c.uv.x * wc;
                    let v = a.uv.y * wa + b.uv.y * wb + c.uv.y * wc;
                    let texel = if letters {
                        texture.px[((v * texture.h as f32) as usize).min(texture.h - 1) * texture.w + ((u * texture.w as f32) as usize).min(texture.w - 1)]
                    } else if behind {
                        let (x, y) = ((u * w as f32) as usize, (v * h as f32) as usize);
                        let c = textures.backdrop[y.min(h - 1) * w + x.min(w - 1)];
                        [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
                    } else {
                        texture.between(u, v)
                    };
                    if texel[3] != 0 {
                        let src = if one_colour {
                            std::array::from_fn(|k| (ca[k] * texel[k] as f32 / 255.0 + 0.5) as u32)
                        } else {
                            std::array::from_fn(|k| ((ca[k] * wa + cb[k] * wb + cc[k] * wc) * texel[k] as f32 / 255.0 + 0.5) as u32)
                        };
                        blend(p, src);
                    }
                    wa += step_a;
                    wb += step_b;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Mesh, Rect, epaint::{ImageDelta, Vertex}, pos2};

    /// A see-through shape made of touching triangles must come out as one even tone.
    #[test]
    fn shared_edges_are_drawn_once() {
        let mut atlas = Textures::default();
        let mut delta = TexturesDelta::default();
        let white = egui::ColorImage::filled([1, 1], Color32::WHITE);
        delta.set.insert(egui::TextureId::default(), [ImageDelta::full(white, Default::default())].into_iter().collect());
        atlas.update(&delta);
        delta.clear();
        for (scale, shift) in [(1.0, 0.0), (1.0, 0.5), (1.25, 0.3), (1.5, 0.5)] {
            let mut mesh = Mesh::default();
            let at = |x: f32, y: f32| Vertex { pos: pos2(x + shift, y + shift), uv: pos2(0.0, 0.0), color: Color32::from_white_alpha(60) };
            // A fan around the middle: edges in every direction, some right on pixel centres.
            mesh.vertices = vec![at(20.0, 20.0), at(4.0, 4.0), at(20.0, 4.0), at(36.0, 4.0), at(36.0, 20.0), at(36.0, 36.0), at(17.0, 36.0), at(4.0, 36.0), at(4.0, 11.0)];
            mesh.indices = (1..=8).flat_map(|i| [0, i, i % 8 + 1]).collect();
            let shape = ClippedPrimitive { clip_rect: Rect::EVERYTHING, primitive: Primitive::Mesh(mesh) };
            let size = 64;
            let mut out = vec![0u32; size * size];
            draw(&mut out, size, size, scale, &atlas, &[shape]);
            let mut seen: Vec<u32> = out.clone();
            seen.sort();
            seen.dedup();
            assert_eq!(seen, [0, 60 << 16 | 60 << 8 | 60], "scale {scale}, shift {shift}");
            let side = 32.0 * scale;
            let filled = out.iter().filter(|p| **p != 0).count() as f32;
            assert!((filled - side * side).abs() <= side, "{filled} pixels at scale {scale}");
        }
    }
}
