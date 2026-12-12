//! Small drawing kit for the editor chrome. All shapes and icons are original
//! and drawn procedurally, no image assets are used.

use macroquad::prelude::*;

pub const BG_TOP: Color = Color::new(0.086, 0.106, 0.125, 1.0);
pub const BG_BOTTOM: Color = Color::new(0.043, 0.055, 0.066, 1.0);
pub const PANEL: Color = Color::new(0.078, 0.098, 0.116, 1.0);
pub const PANEL_RAISED: Color = Color::new(0.108, 0.133, 0.155, 1.0);
pub const PANEL_HOVER: Color = Color::new(0.137, 0.168, 0.196, 1.0);
pub const BORDER: Color = Color::new(0.165, 0.204, 0.235, 1.0);
pub const BORDER_SOFT: Color = Color::new(0.129, 0.161, 0.188, 1.0);
pub const TEXT: Color = Color::new(0.871, 0.910, 0.937, 1.0);
pub const TEXT_SOFT: Color = Color::new(0.690, 0.753, 0.800, 1.0);
pub const MUTED: Color = Color::new(0.475, 0.553, 0.612, 1.0);
pub const ACCENT: Color = Color::new(0.271, 0.878, 0.784, 1.0);
pub const ACCENT_SOFT: Color = Color::new(0.169, 0.549, 0.502, 1.0);
pub const ACCENT_DARK: Color = Color::new(0.055, 0.157, 0.149, 1.0);
pub const AMBER: Color = Color::new(1.0, 0.765, 0.361, 1.0);
pub const DANGER: Color = Color::new(1.0, 0.420, 0.420, 1.0);
pub const VIEW_TOP: Color = Color::new(0.125, 0.153, 0.180, 1.0);
pub const VIEW_BOTTOM: Color = Color::new(0.043, 0.055, 0.066, 1.0);

pub fn alpha(c: Color, a: f32) -> Color {
    Color::new(c.r, c.g, c.b, a)
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

pub fn round_rect(rect: Rect, _radius: f32, color: Color) {
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, color);
}

pub fn round_rect_border(rect: Rect, _radius: f32, thickness: f32, border: Color, fill: Color) {
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, border);
    draw_rectangle(
        rect.x + thickness,
        rect.y + thickness,
        rect.w - thickness * 2.0,
        rect.h - thickness * 2.0,
        fill,
    );
}

pub fn round_rect_outline(rect: Rect, _radius: f32, thickness: f32, color: Color) {
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, thickness, color);
}

pub fn hit(rect: Rect, p: Vec2) -> bool {
    rect.contains(p)
}

pub fn text(font: &Option<Font>, s: &str, x: f32, baseline: f32, size: f32, color: Color) {
    draw_text_ex(
        s,
        x,
        baseline,
        TextParams {
            font: font.as_ref(),
            font_size: size.round().max(6.0) as u16,
            color,
            font_scale: 1.0,
            ..Default::default()
        },
    );
}

pub fn text_w(font: &Option<Font>, s: &str, size: f32) -> f32 {
    measure_text(s, font.as_ref(), size.round().max(6.0) as u16, 1.0).width
}

pub fn text_center(font: &Option<Font>, s: &str, cx: f32, baseline: f32, size: f32, color: Color) {
    let w = text_w(font, s, size);
    text(font, s, cx - w * 0.5, baseline, size, color);
}

pub fn text_right(font: &Option<Font>, s: &str, right: f32, baseline: f32, size: f32, color: Color) {
    let w = text_w(font, s, size);
    text(font, s, right - w, baseline, size, color);
}

pub fn tracked(
    font: &Option<Font>,
    s: &str,
    x: f32,
    baseline: f32,
    size: f32,
    color: Color,
    tracking: f32,
) -> f32 {
    let mut cursor = x;
    for ch in s.chars() {
        let mut buf = [0u8; 4];
        let part = ch.encode_utf8(&mut buf);
        text(font, part, cursor, baseline, size, color);
        cursor += text_w(font, part, size) + tracking;
    }
    cursor - x
}

pub fn wrap(font: &Option<Font>, s: &str, size: f32, max_w: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if text_w(font, &candidate, size) > max_w && !line.is_empty() {
            lines.push(line);
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
}

pub fn button(
    font: &Option<Font>,
    rect: Rect,
    label: &str,
    kind: ButtonKind,
    mouse: Vec2,
    clicked: bool,
) -> bool {
    let hovered = hit(rect, mouse);
    let (fill, border, fg) = match kind {
        ButtonKind::Primary => (
            if hovered {
                mix(ACCENT, WHITE, 0.16)
            } else {
                ACCENT
            },
            if hovered {
                mix(ACCENT, WHITE, 0.35)
            } else {
                ACCENT
            },
            Color::new(0.024, 0.071, 0.067, 1.0),
        ),
        ButtonKind::Secondary => (
            if hovered { PANEL_HOVER } else { PANEL_RAISED },
            if hovered { mix(BORDER, ACCENT, 0.30) } else { BORDER },
            TEXT,
        ),
        ButtonKind::Ghost => (
            if hovered {
                Color::new(1.0, 1.0, 1.0, 0.055)
            } else {
                Color::new(0.0, 0.0, 0.0, 0.0)
            },
            Color::new(0.0, 0.0, 0.0, 0.0),
            if hovered { TEXT } else { TEXT_SOFT },
        ),
    };
    if border.a > 0.0 {
        round_rect_border(rect, 6.0, 1.0, border, fill);
    } else if fill.a > 0.0 {
        round_rect(rect, 6.0, fill);
    }
    let size = 11.5;
    let baseline = rect.y + rect.h * 0.5 + size * 0.36;
    text_center(font, label, rect.x + rect.w * 0.5, baseline, size, fg);
    hovered && clicked
}

pub fn stat_card(font: &Option<Font>, rect: Rect, value: &str, label: &str) {
    round_rect_border(rect, 6.0, 1.0, BORDER_SOFT, PANEL);
    text(font, value, rect.x + 10.0, rect.y + 26.0, 19.0, TEXT);
    tracked(font, label, rect.x + 10.0, rect.y + 43.0, 8.0, MUTED, 0.7);
}

pub fn toggle(font: &Option<Font>, rect: Rect, label: &str, on: bool, mouse: Vec2, clicked: bool) -> bool {
    let hovered = hit(rect, mouse);
    let sw = Rect::new(rect.x + rect.w - 40.0, rect.y + rect.h * 0.5 - 9.0, 34.0, 18.0);
    let sw_hover = hit(sw, mouse);
    let fill = if on {
        if sw_hover {
            mix(ACCENT, WHITE, 0.12)
        } else {
            ACCENT
        }
    } else if sw_hover {
        PANEL_HOVER
    } else {
        PANEL_RAISED
    };
    round_rect(sw, 9.0, fill);
    let knob_x = if on { sw.x + sw.w - 8.0 } else { sw.x + 8.0 };
    draw_circle(knob_x, sw.y + sw.h * 0.5, 6.5, if on { WHITE } else { MUTED });
    text(
        font,
        label,
        rect.x,
        rect.y + rect.h * 0.5 + 4.0,
        11.0,
        if hovered { TEXT } else { TEXT_SOFT },
    );
    (hovered || sw_hover) && clicked
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

fn stroke(a: Vec2, b: Vec2, t: f32, c: Color) {
    draw_line(a.x, a.y, b.x, b.y, t, c);
}

pub fn icon_move(c: Vec2, s: f32, color: Color) {
    // A crisp cursor arrow with a short tail.
    let p0 = c + vec2(-s * 0.35, -s * 0.55);
    let p1 = c + vec2(s * 0.02, s * 0.42);
    let p2 = c + vec2(s * 0.43, s * 0.06);
    let p3 = c + vec2(s * 0.10, s * 0.02);
    draw_triangle(p0, p1, p3, color);
    draw_triangle(p0, p3, p2, color);
    stroke(c + vec2(s * 0.12, s * 0.10), c + vec2(s * 0.36, s * 0.40), 1.6, color);
}

pub fn icon_draw(c: Vec2, s: f32, color: Color) {
    let a = c + vec2(-s * 0.45, -s * 0.24);
    let b = c + vec2(s * 0.05, -s * 0.48);
    let d = c + vec2(s * 0.48, -s * 0.02);
    let e = c + vec2(-s * 0.05, s * 0.44);
    stroke(a, b, 1.5, color);
    stroke(b, d, 1.5, color);
    stroke(d, e, 1.5, color);
    stroke(e, a, 1.5, color);
    for p in [a, b, d, e] {
        draw_circle(p.x, p.y, 1.9, color);
    }
}

pub fn icon_select(c: Vec2, s: f32, color: Color) {
    // Cuatro corchetes de esquina: el glifo clásico de selección.
    let x0 = c.x - s * 0.42;
    let x1 = c.x + s * 0.42;
    let y0 = c.y - s * 0.42;
    let y1 = c.y + s * 0.42;
    let l = s * 0.34;
    let w = 2.0;
    stroke(vec2(x0, y0 + l), vec2(x0, y0), w, color);
    stroke(vec2(x0, y0), vec2(x0 + l, y0), w, color);
    stroke(vec2(x1 - l, y0), vec2(x1, y0), w, color);
    stroke(vec2(x1, y0), vec2(x1, y0 + l), w, color);
    stroke(vec2(x0, y1 - l), vec2(x0, y1), w, color);
    stroke(vec2(x0, y1), vec2(x0 + l, y1), w, color);
    stroke(vec2(x1 - l, y1), vec2(x1, y1), w, color);
    stroke(vec2(x1, y1 - l), vec2(x1, y1), w, color);
}

pub fn icon_erase(c: Vec2, s: f32, color: Color) {
    draw_circle_lines(c.x, c.y, s * 0.40, 1.4, color);
    stroke(c + vec2(-s * 0.22, -s * 0.22), c + vec2(s * 0.22, s * 0.22), 1.8, color);
    stroke(c + vec2(s * 0.22, -s * 0.22), c + vec2(-s * 0.22, s * 0.22), 1.8, color);
}

pub fn icon_relax(c: Vec2, s: f32, color: Color) {
    // Circulo con una onda suave dentro: el pincel de relajacion.
    draw_circle_lines(c.x, c.y, s * 0.42, 1.4, color);
    let n = 24;
    let mut prev: Option<Vec2> = None;
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let x = c.x - s * 0.26 + t * s * 0.52;
        let y = c.y + (t * std::f32::consts::PI * 3.0).sin() * s * 0.12;
        let p = vec2(x, y);
        if let Some(a) = prev {
            stroke(a, p, 1.4, color);
        }
        prev = Some(p);
    }
}

pub fn icon_fill(c: Vec2, s: f32, color: Color) {
    // Hueco entre dos lineas: se rellena con un quad punteado.
    let h = s * 0.42;
    let w = s * 0.30;
    stroke(vec2(c.x - w, c.y - h), vec2(c.x - w, c.y + h), 1.6, color);
    stroke(vec2(c.x + w, c.y - h), vec2(c.x + w, c.y + h), 1.6, color);
    // Quads del relleno (dos filas punteadas).
    for col in [-1.0f32, 1.0] {
        let cx = c.x + col * w * 0.5;
        draw_circle(cx, c.y - s * 0.22, s * 0.055, color);
        draw_circle(cx, c.y, s * 0.055, color);
        draw_circle(cx, c.y + s * 0.22, s * 0.055, color);
    }
}

pub fn icon_loop(c: Vec2, s: f32, color: Color) {
    let w = s * 0.70;
    let h = s * 0.56;
    let p = [
        vec2(c.x - w * 0.5, c.y - h * 0.5),
        vec2(c.x + w * 0.5, c.y - h * 0.5),
        vec2(c.x + w * 0.5, c.y + h * 0.5),
        vec2(c.x - w * 0.5, c.y + h * 0.5),
    ];
    for i in 0..4 {
        stroke(p[i], p[(i + 1) % 4], 1.3, color);
    }
    // Corte central: la linea que se inserta, con sus dos puntos.
    stroke(
        vec2(c.x, c.y - h * 0.5 - s * 0.16),
        vec2(c.x, c.y + h * 0.5 + s * 0.16),
        1.7,
        color,
    );
    draw_circle(c.x, c.y - h * 0.5, 1.9, color);
    draw_circle(c.x, c.y + h * 0.5, 1.9, color);
}

pub fn icon_tri(c: Vec2, s: f32, color: Color) {
    let a = c + vec2(0.0, -s * 0.48);
    let b = c + vec2(s * 0.46, s * 0.40);
    let d = c + vec2(-s * 0.46, s * 0.40);
    for (p, q) in [(a, b), (b, d), (d, a)] {
        stroke(p, q, 1.6, color);
    }
    for p in [a, b, d] {
        draw_circle(p.x, p.y, 1.9, color);
    }
}

pub fn icon_pencil(c: Vec2, s: f32, color: Color) {
    // Lápiz inclinado con la punta abajo a la izquierda.
    let tip = c + vec2(-s * 0.42, s * 0.42);
    let back = c + vec2(s * 0.30, -s * 0.44);
    let dir = (back - tip).normalize_or_zero();
    let perp = vec2(-dir.y, dir.x) * s * 0.13;
    draw_triangle(tip, back + perp, back - perp, color);
    stroke(
        c + vec2(-s * 0.50, s * 0.50),
        c + vec2(-s * 0.34, s * 0.34),
        1.6,
        color,
    );
}

pub fn icon_symmetry(c: Vec2, s: f32, color: Color) {
    let a = c + vec2(-s * 0.50, -s * 0.35);
    let b = c + vec2(-s * 0.50, s * 0.35);
    let d = c + vec2(-s * 0.12, 0.0);
    stroke(a, b, 1.4, color);
    stroke(a, d, 1.4, color);
    stroke(b, d, 1.4, color);
    let a2 = c + vec2(s * 0.50, -s * 0.35);
    let b2 = c + vec2(s * 0.50, s * 0.35);
    let d2 = c + vec2(s * 0.12, 0.0);
    stroke(a2, b2, 1.4, color);
    stroke(a2, d2, 1.4, color);
    stroke(b2, d2, 1.4, color);
    for k in 0..3 {
        let y = c.y - s * 0.28 + k as f32 * s * 0.28;
        stroke(vec2(c.x - 2.0, y), vec2(c.x + 2.0, y), 1.0, alpha(color, 0.5));
    }
}

pub fn icon_frame(c: Vec2, s: f32, color: Color) {
    let h = s * 0.42;
    let v = s * 0.55;
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let p = c + vec2(sx * v, sy * h);
        stroke(p, p + vec2(-sx * s * 0.22, 0.0), 1.5, color);
        stroke(p, p + vec2(0.0, -sy * s * 0.22), 1.5, color);
    }
    draw_rectangle(c.x - 2.5, c.y - 2.5, 5.0, 5.0, color);
}

pub fn icon_grid(c: Vec2, s: f32, color: Color) {
    let w = s * 0.75;
    let h = s * 0.65;
    draw_rectangle_lines(c.x - w * 0.5, c.y - h * 0.5, w, h, 1.2, color);
    stroke(c + vec2(0.0, -h * 0.5), c + vec2(0.0, h * 0.5), 1.0, color);
    stroke(c + vec2(-w * 0.5, 0.0), c + vec2(w * 0.5, 0.0), 1.0, color);
}

pub fn icon_undo(c: Vec2, s: f32, color: Color) {
    // Flecha hacia la izquierda con cola: se lee mejor que el circulo anterior.
    let tip = c + vec2(-s * 0.38, 0.0);
    let tail = c + vec2(s * 0.30, 0.0);
    stroke(tip, tail, 1.8, color);
    stroke(tip, tip + vec2(s * 0.22, -s * 0.22), 1.8, color);
    stroke(tip, tip + vec2(s * 0.22, s * 0.22), 1.8, color);
    stroke(tail, tail + vec2(0.0, -s * 0.16), 1.6, color);
    stroke(tail, tail + vec2(0.0, s * 0.16), 1.6, color);
}

pub fn icon_redo(c: Vec2, s: f32, color: Color) {
    let tip = c + vec2(s * 0.38, 0.0);
    let tail = c + vec2(-s * 0.30, 0.0);
    stroke(tip, tail, 1.8, color);
    stroke(tip, tip + vec2(-s * 0.22, -s * 0.22), 1.8, color);
    stroke(tip, tip + vec2(-s * 0.22, s * 0.22), 1.8, color);
    stroke(tail, tail + vec2(0.0, -s * 0.16), 1.6, color);
    stroke(tail, tail + vec2(0.0, s * 0.16), 1.6, color);
}

pub fn icon_export(c: Vec2, s: f32, color: Color) {
    let box_rect = Rect::new(c.x - s * 0.38, c.y - s * 0.10, s * 0.76, s * 0.46);
    stroke(vec2(box_rect.x, box_rect.y + box_rect.h), vec2(box_rect.x, box_rect.y), 1.4, color);
    stroke(vec2(box_rect.x + box_rect.w, box_rect.y + box_rect.h), vec2(box_rect.x + box_rect.w, box_rect.y), 1.4, color);
    stroke(vec2(box_rect.x, box_rect.y + box_rect.h), vec2(box_rect.x + box_rect.w, box_rect.y + box_rect.h), 1.4, color);
    stroke(c + vec2(0.0, -s * 0.48), c + vec2(0.0, s * 0.12), 1.5, color);
    let tip = c + vec2(0.0, s * 0.20);
    stroke(tip, tip + vec2(-s * 0.15, -s * 0.15), 1.5, color);
    stroke(tip, tip + vec2(s * 0.15, -s * 0.15), 1.5, color);
}

pub fn icon_folder(c: Vec2, s: f32, color: Color) {
    let w = s * 0.8;
    let h = s * 0.58;
    let x = c.x - w * 0.5;
    let y = c.y - h * 0.5 + s * 0.07;
    stroke(vec2(x, y + h), vec2(x, y), 1.3, color);
    stroke(vec2(x, y), vec2(x + w * 0.36, y), 1.3, color);
    stroke(vec2(x + w * 0.36, y), vec2(x + w * 0.44, y + h * 0.22), 1.3, color);
    stroke(vec2(x + w * 0.44, y + h * 0.22), vec2(x + w, y + h * 0.22), 1.3, color);
    stroke(vec2(x + w, y + h * 0.22), vec2(x + w, y + h), 1.3, color);
    stroke(vec2(x, y + h), vec2(x + w, y + h), 1.3, color);
}

pub fn icon_cube(c: Vec2, s: f32, color: Color) {
    let top = c + vec2(0.0, -s * 0.42);
    let left = c + vec2(-s * 0.40, -s * 0.16);
    let right = c + vec2(s * 0.40, -s * 0.16);
    let mid = c + vec2(0.0, s * 0.10);
    let bl = c + vec2(-s * 0.40, s * 0.26);
    let br = c + vec2(s * 0.40, s * 0.26);
    let bottom = c + vec2(0.0, s * 0.48);
    stroke(top, left, 1.1, color);
    stroke(top, right, 1.1, color);
    stroke(left, mid, 1.1, color);
    stroke(right, mid, 1.1, color);
    stroke(left, bl, 1.1, color);
    stroke(right, br, 1.1, color);
    stroke(bl, bottom, 1.1, color);
    stroke(br, bottom, 1.1, color);
    stroke(mid, bottom, 1.1, color);
}

pub fn icon_help(c: Vec2, s: f32, color: Color) {
    draw_circle_lines(c.x, c.y, s * 0.46, 1.3, color);
    text_center(&None, "?", c.x, c.y + s * 0.22, s * 0.66, color);
}

pub fn icon_close(c: Vec2, s: f32, color: Color) {
    stroke(c + vec2(-s * 0.24, -s * 0.24), c + vec2(s * 0.24, s * 0.24), 1.6, color);
    stroke(c + vec2(s * 0.24, -s * 0.24), c + vec2(-s * 0.24, s * 0.24), 1.6, color);
}

pub fn crosshair(c: Vec2, r: f32, color: Color) {
    draw_circle_lines(c.x, c.y, r, 1.0, color);
    draw_circle(c.x, c.y, 1.4, color);
}
