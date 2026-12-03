//! The start page: the navigation sidebar and, until the library grid
//! arrives, a panel for opening images.

use egui::{
    Align, CornerRadius, Frame as Panel, Layout, Margin, Rect, Sense, Stroke, Vec2, pos2, vec2,
};
use theia_core::color::Output;

use super::{Action, Frame};
use crate::folder;
use crate::icons::Icon;
use crate::session::Page;
use crate::theme::{self, tone};
use crate::widgets;

pub fn show(ui: &mut egui::Ui, frame: &mut Frame<'_>) {
    navigation(ui, frame);
    egui::CentralPanel::default()
        .frame(Panel::NONE.fill(tone::PAGE))
        .show(ui, |ui| {
            // The page's header band.
            let (band, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
            ui.painter()
                .rect_filled(band, CornerRadius::ZERO, tone::HEADER);
            ui.painter().text(
                pos2(band.left() + 32.0, band.center().y),
                egui::Align2::LEFT_CENTER,
                "Library",
                theme::strong(theme::TITLE),
                tone::TEXT,
            );

            let available = ui.available_rect_before_wrap();
            let panel = Rect::from_min_max(
                available.min + vec2(32.0, 20.0),
                available.max - vec2(32.0, 32.0),
            );
            ui.painter()
                .rect_filled(panel, CornerRadius::same(6), tone::PANEL);
            ui.scope_builder(egui::UiBuilder::new().max_rect(panel.shrink(32.0)), |ui| {
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    let content_height = 300.0;
                    ui.add_space(((ui.available_height() - content_height) / 2.0).max(0.0));
                    ui.set_max_width(460.0);
                    welcome(ui, frame);
                });
            });
        });
}

fn welcome(ui: &mut egui::Ui, frame: &mut Frame<'_>) {
    let accent = frame.accent;
    let (icon, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
    Icon::Library.paint(ui, icon, tone::MUTED);
    ui.add_space(8.0);

    let has_folder = !frame.session.files.is_empty();
    let (title, text) = match (&frame.session.folder, has_folder) {
        (Some(folder), true) => (
            folder::file_name(folder),
            format!(
                "{} images. Open the image view to step through them, or open another folder \
                 or image. You can also drop images or a folder anywhere in this window.",
                frame.session.files.len()
            ),
        ),
        _ => (
            "Nothing open yet".to_owned(),
            "Open a folder to browse its images, or a single image. You can also drop images \
             or a folder anywhere in this window."
                .to_owned(),
        ),
    };
    widgets::label(ui, title, theme::strong(20.0), tone::TEXT);
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(text)
            .color(tone::MUTED)
            .font(theme::text(theme::BODY)),
    );
    ui.add_space(16.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let buttons_width = if has_folder { 470.0 } else { 290.0 };
        ui.add_space(((ui.available_width() - buttons_width) / 2.0).max(0.0));
        if has_folder
            && widgets::solid_button(ui, accent, "View images", Icon::OpenImage, true).clicked()
        {
            frame.session.page = Page::Image;
        }
        if widgets::solid_button(ui, accent, "Open folder", Icon::OpenFolder, !has_folder).clicked()
        {
            frame.actions.push(Action::OpenFolderDialog);
        }
        if widgets::solid_button(ui, accent, "Open image", Icon::OpenImage, false).clicked() {
            frame.actions.push(Action::OpenImageDialog);
        }
    });
    ui.add_space(12.0);
    widgets::label(
        ui,
        "Ctrl+O opens an image · Ctrl+Shift+O opens a folder",
        theme::text(theme::SMALL),
        tone::MUTED,
    );
    if let Some(notice) = frame.notice {
        ui.add_space(12.0);
        ui.label(egui::RichText::new(notice).color(tone::WARN));
    }
}

/// The navigation sidebar: the app's name, Library, the folders and the
/// output status.
fn navigation(ui: &mut egui::Ui, frame: &mut Frame<'_>) {
    let accent = frame.accent;
    egui::Panel::left("navigation")
        .resizable(false)
        .exact_size(264.0)
        .frame(
            Panel::NONE
                .fill(tone::PAGE)
                .inner_margin(Margin::symmetric(16, 20))
                .stroke(Stroke::NONE),
        )
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                widgets::label(ui, "theia", theme::strong(20.0), tone::TEXT);
            });
            ui.add_space(20.0);

            // Library, the current page.
            let (item, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
            ui.painter()
                .rect_filled(item, CornerRadius::same(6), accent.fill);
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(item.left(), item.center().y - 9.0), vec2(3.0, 18.0)),
                CornerRadius::same(2),
                accent.color,
            );
            Icon::Library.paint(
                ui,
                Rect::from_center_size(
                    pos2(item.left() + 26.0, item.center().y),
                    Vec2::splat(20.0),
                ),
                accent.color,
            );
            ui.painter().text(
                pos2(item.left() + 48.0, item.center().y),
                egui::Align2::LEFT_CENTER,
                "Library",
                theme::strong(theme::BODY),
                tone::TEXT,
            );

            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                widgets::label(ui, "Folders", theme::text(theme::SMALL), tone::MUTED);
            });
            ui.add_space(4.0);
            folders(ui, frame);

            // The output status at the bottom.
            let bottom = ui.max_rect().bottom();
            let status = Rect::from_min_max(
                pos2(ui.max_rect().left() + 16.0, bottom - 44.0),
                pos2(ui.max_rect().right(), bottom),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(status), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (color, label) = match frame.output {
                        Output::ScRgb => (tone::OK, "HDR output"),
                        Output::Sdr => (tone::MARK, "SDR output"),
                    };
                    widgets::dot(ui, color);
                    widgets::label(ui, label, theme::text(theme::BODY), tone::MUTED);
                });
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    widgets::label(
                        ui,
                        format!("SDR white {:.0} nits", frame.session.viewing.sdr_white_nits),
                        theme::text(theme::SMALL),
                        tone::MUTED,
                    );
                });
            });
        });
}

fn folders(ui: &mut egui::Ui, frame: &mut Frame<'_>) {
    let Some(folder) = frame.session.folder.clone() else {
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            widgets::label(
                ui,
                "None opened yet",
                theme::text(theme::SMALL),
                tone::MUTED,
            );
        });
        return;
    };
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(row, CornerRadius::same(6), tone::HOVER);
    }
    let name = folder::file_name(&folder);
    let galley = ui.painter().layout(
        name,
        theme::strong(theme::BODY),
        tone::TEXT,
        row.width() - 32.0,
    );
    ui.painter().galley(
        pos2(row.left() + 16.0, row.center().y - galley.size().y / 2.0),
        galley,
        tone::TEXT,
    );
    if response
        .on_hover_text(folder.display().to_string())
        .clicked()
    {
        frame.session.page = Page::Image;
    }
}
