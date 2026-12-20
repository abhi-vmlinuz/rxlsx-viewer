use egui::{Color32, CornerRadius, Stroke, Visuals};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg_canvas: Color32,
    pub bg_panel: Color32,
    pub bg_toolbar: Color32,
    pub bg_header: Color32,
    pub bg_row_alt: Color32,
    pub bg_row_hover: Color32,
    pub bg_cell_selected: Color32,
    pub bg_match: Color32,
    pub bg_match_active: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub number: Color32,
    pub bool_true: Color32,
    pub bool_false: Color32,
    pub error: Color32,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            bg_canvas: Color32::from_rgb(0x14, 0x18, 0x1b),
            bg_panel: Color32::from_rgb(0x1a, 0x1f, 0x24),
            bg_toolbar: Color32::from_rgb(0x1d, 0x23, 0x29),
            bg_header: Color32::from_rgb(0x21, 0x28, 0x2f),
            bg_row_alt: Color32::from_rgb(0x17, 0x1c, 0x20),
            bg_row_hover: Color32::from_rgb(0x22, 0x2b, 0x31),
            bg_cell_selected: Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 0x24),
            bg_match: Color32::from_rgba_unmultiplied(0xf5, 0x9e, 0x0b, 0x2e),
            bg_match_active: Color32::from_rgba_unmultiplied(0xf5, 0x9e, 0x0b, 0x62),
            border: Color32::from_rgb(0x2d, 0x36, 0x3f),
            border_subtle: Color32::from_rgb(0x23, 0x2a, 0x31),
            text: Color32::from_rgb(0xe6, 0xed, 0xf3),
            text_muted: Color32::from_rgb(0x9a, 0xa6, 0xb2),
            text_dim: Color32::from_rgb(0x6e, 0x7b, 0x87),
            accent: Color32::from_rgb(0x2e, 0xc2, 0x7e),
            accent_soft: Color32::from_rgba_unmultiplied(0x2e, 0xc2, 0x7e, 0x22),
            accent_text: Color32::from_rgb(0x57, 0xdc, 0x9e),
            number: Color32::from_rgb(0xd4, 0xe8, 0xe2),
            bool_true: Color32::from_rgb(0x57, 0xdc, 0x9e),
            bool_false: Color32::from_rgb(0xf2, 0x9c, 0x6b),
            error: Color32::from_rgb(0xf0, 0x71, 0x78),
        }
    }

    pub fn light() -> Self {
        Self {
            bg_canvas: Color32::from_rgb(0xff, 0xff, 0xff),
            bg_panel: Color32::from_rgb(0xf7, 0xf9, 0xfa),
            bg_toolbar: Color32::from_rgb(0xf2, 0xf5, 0xf7),
            bg_header: Color32::from_rgb(0xea, 0xef, 0xf3),
            bg_row_alt: Color32::from_rgb(0xf4, 0xf7, 0xf5),
            bg_row_hover: Color32::from_rgb(0xe2, 0xef, 0xe7),
            bg_cell_selected: Color32::from_rgba_unmultiplied(0x16, 0x80, 0x3c, 0x1a),
            bg_match: Color32::from_rgba_unmultiplied(0xf5, 0x9e, 0x0b, 0x38),
            bg_match_active: Color32::from_rgba_unmultiplied(0xf5, 0x9e, 0x0b, 0x6a),
            border: Color32::from_rgb(0xc3, 0xce, 0xda),
            border_subtle: Color32::from_rgb(0xdc, 0xe3, 0xeb),
            text: Color32::from_rgb(0x11, 0x18, 0x27),
            text_muted: Color32::from_rgb(0x2c, 0x38, 0x48),
            text_dim: Color32::from_rgb(0x47, 0x55, 0x69),
            accent: Color32::from_rgb(0x16, 0x80, 0x3c),
            accent_soft: Color32::from_rgba_unmultiplied(0x16, 0x80, 0x3c, 0x16),
            accent_text: Color32::from_rgb(0x0d, 0x5b, 0x2a),
            number: Color32::from_rgb(0x0f, 0x17, 0x2a),
            bool_true: Color32::from_rgb(0x0d, 0x5b, 0x2a),
            bool_false: Color32::from_rgb(0x9a, 0x34, 0x12),
            error: Color32::from_rgb(0xb9, 0x1c, 0x1c),
        }
    }

    pub fn apply(&self, ctx: &egui::Context, dark: bool) {
        let mut visuals = if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        visuals.panel_fill = self.bg_panel;
        visuals.window_fill = self.bg_toolbar;
        visuals.extreme_bg_color = self.bg_canvas;
        visuals.faint_bg_color = self.bg_row_alt;
        visuals.override_text_color = Some(self.text);

        visuals.selection.bg_fill = self.accent_soft;
        visuals.selection.stroke = Stroke::new(1.0_f32, self.accent);

        visuals.widgets.noninteractive.bg_fill = self.bg_panel;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.border_subtle);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text);

        visuals.widgets.inactive.bg_fill = self.bg_header;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

        visuals.widgets.hovered.bg_fill = self.bg_row_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.accent);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

        visuals.widgets.active.bg_fill = self.accent_soft;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.accent_text);
        visuals.widgets.active.corner_radius = CornerRadius::same(5);

        ctx.set_visuals(visuals);
    }
}
