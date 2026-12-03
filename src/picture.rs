//! Pictures of panels: right-click a panel with a chart (or the year card)
//! to copy it to the clipboard or save it as a PNG. The window is
//! screenshotted a couple of frames later, once the menu has closed, and
//! cropped to the panel.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, ColorImage, Context, Id, Rect, Response, Ui};

use crate::theme::{self, Palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Copy,
    Save,
}

/// A picture asked for, waiting for the menu to clear from the screen.
#[derive(Clone, Copy, Debug)]
struct Pending {
    rect: Rect,
    act: Act,
    frames: u8,
}

/// What a screenshot was taken for, carried through egui's user data.
#[derive(Clone, Copy, Debug)]
struct Shot {
    rect: Rect,
    act: Act,
}

fn pending_id() -> Id {
    Id::new("picture-pending")
}

fn taking_id() -> Id {
    Id::new("picture-taking")
}

fn flash_id() -> Id {
    Id::new("picture-flash")
}

/// True while a picture is being taken, so charts leave out their hover
/// read-out.
pub fn taking(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(taking_id()).unwrap_or(false))
}

/// Ask for a picture of `rect`.
pub fn request(ctx: &Context, rect: Rect, act: Act) {
    ctx.data_mut(|d| {
        d.insert_temp(
            pending_id(),
            Pending {
                rect,
                act,
                frames: 2,
            },
        );
        d.insert_temp(taking_id(), true);
    });
    ctx.request_repaint();
}

/// The right-click menu for a panel: opens on a right-click anywhere in
/// `rect`, whatever is under the pointer.
pub fn menu(ui: &Ui, response: &Response) {
    let rect = response.rect;
    let opened = ui.input(|i| {
        i.pointer.secondary_clicked()
            && i.pointer
                .interact_pos()
                .is_some_and(|q| rect.contains(q) && ui.clip_rect().contains(q))
    });
    egui::Popup::from_response(response)
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .open_memory(opened.then_some(egui::SetOpenCommand::Bool(true)))
        .at_pointer_fixed()
        .show(|ui| {
            ui.set_min_width(150.0);
            if ui.button("Copy picture").clicked() {
                request(ui.ctx(), rect, Act::Copy);
                ui.close();
            }
            if ui.button("Save picture…").clicked() {
                request(ui.ctx(), rect, Act::Save);
                ui.close();
            }
        });
}

/// Run once a frame: take any picture asked for, and show what came of the
/// last one. `folder` is where pictures are offered to be saved.
pub fn handle(ctx: &Context, folder: &std::path::Path) {
    if let Some(mut p) = ctx.data(|d| d.get_temp::<Pending>(pending_id())) {
        if p.frames == 0 {
            ctx.data_mut(|d| d.remove::<Pending>(pending_id()));
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                Shot {
                    rect: p.rect,
                    act: p.act,
                },
            )));
        } else {
            p.frames -= 1;
            ctx.data_mut(|d| d.insert_temp(pending_id(), p));
        }
        ctx.request_repaint();
    }
    let shots: Vec<(Shot, Arc<ColorImage>)> = ctx.input(|i| {
        i.raw
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Screenshot {
                    user_data, image, ..
                } => user_data
                    .data
                    .as_ref()
                    .and_then(|d| d.downcast_ref::<Shot>())
                    .map(|s| (*s, image.clone())),
                _ => None,
            })
            .collect()
    });
    for (shot, image) in shots {
        ctx.data_mut(|d| d.insert_temp(taking_id(), false));
        let ppp = ctx.pixels_per_point();
        let screen = Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(image.width() as f32, image.height() as f32) / ppp,
        );
        let rect = shot.rect.intersect(screen);
        let message = if rect.width() < 2.0 || rect.height() < 2.0 {
            "Scroll the panel into view first".to_string()
        } else {
            let part = image.region(&rect, Some(ppp));
            let cut = rect != shot.rect;
            let done = match shot.act {
                Act::Copy => copy(&part).map(|_| "Picture copied".to_string()),
                Act::Save => save(&part, folder).map(|p| match p {
                    Some(p) => format!(
                        "Saved {}",
                        p.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    None => String::new(),
                }),
            };
            match done {
                Ok(m) if m.is_empty() => m,
                Ok(m) if cut => format!("{m} (only the part on screen)"),
                Ok(m) => m,
                Err(e) => e,
            }
        };
        if !message.is_empty() {
            ctx.data_mut(|d| d.insert_temp(flash_id(), (message, Instant::now())));
        }
    }
    flash(ctx);
}

/// A short note in the window's bottom corner for a few seconds.
fn flash(ctx: &Context) {
    let Some((text, at)) = ctx.data(|d| d.get_temp::<(String, Instant)>(flash_id())) else {
        return;
    };
    let age = at.elapsed();
    if age > Duration::from_secs(4) {
        ctx.data_mut(|d| d.remove::<(String, Instant)>(flash_id()));
        return;
    }
    ctx.request_repaint_after(Duration::from_millis(200));
    let p = Palette::of(ctx);
    let screen = ctx.content_rect();
    egui::Area::new(Id::new("picture-flash-area"))
        .order(egui::Order::Tooltip)
        .pivot(Align2::RIGHT_BOTTOM)
        .fixed_pos(screen.right_bottom() - egui::vec2(20.0, 20.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.ink)
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(text)
                            .font(theme::body(14.0))
                            .color(p.paper),
                    );
                });
        });
}

fn copy(image: &ColorImage) -> Result<(), String> {
    let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    arboard::Clipboard::new()
        .and_then(|mut c| {
            c.set_image(arboard::ImageData {
                width: image.width(),
                height: image.height(),
                bytes: bytes.into(),
            })
        })
        .map_err(|e| format!("Couldn't copy the picture: {e}"))
}

/// Encode a picture as PNG.
pub fn png_bytes(image: &ColorImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, image.width() as u32, image.height() as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
        w.write_image_data(&bytes).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Ask where to save, starting in `folder`; None if the person cancels.
fn save(image: &ColorImage, folder: &std::path::Path) -> Result<Option<PathBuf>, String> {
    let name = format!(
        "Isobar {}.png",
        chrono::Local::now().format("%Y-%m-%d %H%M%S")
    );
    let _ = std::fs::create_dir_all(folder);
    // For testing where there's no file dialog: save straight there.
    let fixed = std::env::var_os("ISOBAR_PICTURE_TO").map(PathBuf::from);
    let Some(path) = fixed.or_else(|| {
        rfd::FileDialog::new()
            .set_directory(folder)
            .set_file_name(&name)
            .add_filter("PNG picture", &["png"])
            .save_file()
    }) else {
        return Ok(None);
    };
    let bytes = png_bytes(image).map_err(|e| format!("Couldn't make the picture: {e}"))?;
    std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save {}: {e}", path.display()))?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_png() {
        let image = ColorImage::new([3, 2], vec![egui::Color32::RED; 6]);
        let bytes = png_bytes(&image).unwrap();
        assert_eq!(&bytes[1..4], b"PNG");
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let reader = decoder.read_info().unwrap();
        assert_eq!(reader.info().width, 3);
        assert_eq!(reader.info().height, 2);
    }
}
