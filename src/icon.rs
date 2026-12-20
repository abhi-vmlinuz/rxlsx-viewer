use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// Paint the Rxlsx gear/bearing spreadsheet emblem at any size inside `rect`.
pub fn paint_logo(painter: &Painter, rect: Rect) {
    let center = rect.center();
    let s = rect.width().min(rect.height());
    let scale = s / 256.0;

    // 24-tooth Rust-inspired gear silhouette
    let teeth = 24;
    let r_root = 104.0 * scale;
    painter.circle_filled(center, r_root + 1.0 * scale, Color32::from_rgb(0x16, 0x80, 0x3c));
    for i in 0..teeth {
        let a = ((i as f32 + 0.5) / teeth as f32) * std::f32::consts::TAU;
        let p = Pos2::new(
            center.x + (r_root + 6.0 * scale) * a.cos(),
            center.y + (r_root + 6.0 * scale) * a.sin(),
        );
        let dir = Vec2::new(a.cos(), a.sin());
        let perp = Vec2::new(-dir.y, dir.x);
        let half_w = 8.0 * scale;
        let half_h = 8.5 * scale;
        let tooth = vec![
            p - perp * half_w - dir * half_h,
            p + perp * half_w - dir * half_h,
            p + perp * (half_w * 0.72) + dir * half_h,
            p - perp * (half_w * 0.72) + dir * half_h,
        ];
        painter.add(Shape::convex_polygon(
            tooth,
            Color32::from_rgb(0x17, 0x88, 0x41),
            Stroke::NONE,
        ));
    }

    // Inner bearing ring
    painter.circle_stroke(
        center,
        93.0 * scale,
        Stroke::new(3.0 * scale, Color32::from_rgba_unmultiplied(0x86, 0xef, 0xac, 0x55)),
    );

    // Spreadsheet card
    let card = Rect::from_min_size(
        Pos2::new(rect.min.x + 52.0 * scale, rect.min.y + 54.0 * scale),
        Vec2::new(144.0 * scale, 140.0 * scale),
    );
    painter.rect_filled(card, CornerRadius::same((16.0 * scale) as u8), Color32::WHITE);

    // Header banner inside card
    let hdr = Rect::from_min_max(card.min, Pos2::new(card.max.x, card.min.y + 34.0 * scale));
    painter.rect_filled(
        hdr,
        CornerRadius {
            nw: (16.0 * scale) as u8,
            ne: (16.0 * scale) as u8,
            sw: 0,
            se: 0,
        },
        Color32::from_rgb(0x0f, 0x5c, 0x2b),
    );

    // Grid lines
    let grid_stroke = Stroke::new((2.5 * scale).max(0.5), Color32::from_rgb(0xb8, 0xd8, 0xc4));
    let x1 = card.min.x + 44.0 * scale;
    let x2 = card.min.x + 94.0 * scale;
    let y1 = card.min.y + 70.0 * scale;
    let y2 = card.min.y + 105.0 * scale;
    painter.line_segment([Pos2::new(x1, hdr.max.y), Pos2::new(x1, card.max.y)], grid_stroke);
    painter.line_segment([Pos2::new(x2, hdr.max.y), Pos2::new(x2, card.max.y)], grid_stroke);
    painter.line_segment([Pos2::new(card.min.x, y1), Pos2::new(card.max.x, y1)], grid_stroke);
    painter.line_segment([Pos2::new(card.min.x, y2), Pos2::new(card.max.x, y2)], grid_stroke);

    // Active green highlighted cell
    if s >= 28.0 {
        let active = Rect::from_min_max(Pos2::new(x1, y2), Pos2::new(x2, card.max.y));
        painter.rect_filled(
            active,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 0x40),
        );
        painter.rect_stroke(
            active,
            CornerRadius::ZERO,
            Stroke::new((3.0 * scale).max(1.0), Color32::from_rgb(0x16, 0xa3, 0x4a)),
            egui::StrokeKind::Inside,
        );
    }

    // Squircle R badge
    let badge = Rect::from_min_size(
        Pos2::new(rect.min.x + 158.0 * scale, rect.min.y + 156.0 * scale),
        Vec2::new(54.0 * scale, 54.0 * scale),
    );
    painter.rect_filled(
        badge,
        CornerRadius::same((15.0 * scale).max(3.0) as u8),
        Color32::from_rgb(0x11, 0x48, 0x26),
    );
    painter.rect_stroke(
        badge,
        CornerRadius::same((15.0 * scale).max(3.0) as u8),
        Stroke::new((2.0 * scale).max(0.75), Color32::from_rgb(0x4a, 0xde, 0x80)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        "R",
        FontId::proportional((34.0 * scale).max(8.0)),
        Color32::WHITE,
    );
}

/// Generate a crisp 64×64 RGBA window icon (no external image-decoding crate needed).
pub fn window_icon() -> egui::IconData {
    let size = 64u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let c = size as f32 * 0.5;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let dx = fx - c;
            let dy = fy - c;
            let dist = (dx * dx + dy * dy).sqrt();
            let angle = dy.atan2(dx);

            // Gear outer radius with 18 smooth teeth
            let tooth = ((angle * 18.0).cos() * 0.5 + 0.5).powf(0.45);
            let outer_r = 25.5 + tooth * 4.5;

            let idx = ((y * size + x) * 4) as usize;
            if dist <= outer_r {
                // Smooth emerald gradient background
                let t = ((fx + fy) / (size as f32 * 2.0)).clamp(0.0, 1.0);
                let mut r = (31.0 * (1.0 - t) + 12.0 * t) as u8;
                let mut g = (168.0 * (1.0 - t) + 74.0 * t) as u8;
                let mut b = (91.0 * (1.0 - t) + 36.0 * t) as u8;

                // White spreadsheet card region
                if (14.0..48.0).contains(&fx) && (14.0..48.0).contains(&fy) {
                    if fy < 22.0 {
                        r = 15;
                        g = 92;
                        b = 43;
                    } else if (29.0..30.2).contains(&fy)
                        || (38.0..39.2).contains(&fy)
                        || (25.0..26.2).contains(&fx)
                        || (36.5..37.7).contains(&fx)
                    {
                        r = 180;
                        g = 214;
                        b = 192;
                    } else if (30.2..38.0).contains(&fy) {
                        r = 224;
                        g = 240;
                        b = 230;
                    } else {
                        r = 252;
                        g = 255;
                        b = 253;
                    }
                }

                // Bottom-right dark-forest R badge tile
                if (39.0..54.0).contains(&fx) && (39.0..54.0).contains(&fy) {
                    r = 16;
                    g = 68;
                    b = 36;
                }

                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
    }

    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}
