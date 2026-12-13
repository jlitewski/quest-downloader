//! Integración con el escritorio: fuentes, navegador y carpetas.

use eframe::egui;

pub(crate) fn setup_fonts(ctx: &egui::Context) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let mut fonts = egui::FontDefinitions::default();
    for (name, file) in [("SegoeUI", "segoeui.ttf"), ("SegoeUI-Bold", "segoeuib.ttf")] {
        let p = std::path::Path::new(&windir).join("Fonts").join(file);
        if let Ok(bytes) = std::fs::read(p) {
            fonts
                .font_data
                .insert(name.into(), egui::FontData::from_owned(bytes).into());
        }
    }
    if fonts.font_data.contains_key("SegoeUI") {
        for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(fam)
                .or_default()
                .insert(0, "SegoeUI".into());
        }
        ctx.set_fonts(fonts);
    }
}

/// Lanza un proceso sin bloquear y sin dejar zombis (espera en un hilo).
pub(crate) fn spawn_detached(mut cmd: std::process::Command) -> bool {
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

#[cfg(windows)]
pub(crate) fn open_url(url: &str) {
    let mut cmd = std::process::Command::new("rundll32");
    cmd.args(["url.dll,FileProtocolHandler", url]);
    spawn_detached(cmd);
}

#[cfg(not(windows))]
pub(crate) fn open_url(url: &str) {
    for (prog, args) in [("xdg-open", vec![]), ("gio", vec!["open"])] {
        let mut cmd = std::process::Command::new(prog);
        cmd.args(args).arg(url);
        if spawn_detached(cmd) {
            return;
        }
    }
    // $BROWSER como último recurso (admite "prog arg...").
    if let Some(list) = std::env::var_os("BROWSER") {
        let list = list.to_string_lossy().into_owned();
        for entry in list.split(':') {
            let mut parts = entry.split_whitespace();
            let Some(prog) = parts.next() else { continue };
            let mut cmd = std::process::Command::new(prog);
            cmd.args(parts).arg(url);
            if spawn_detached(cmd) {
                return;
            }
        }
    }
}

#[cfg(windows)]
pub(crate) fn open_folder(path: &std::path::Path) {
    let mut cmd = std::process::Command::new("explorer");
    cmd.arg(path);
    spawn_detached(cmd);
}

#[cfg(not(windows))]
pub(crate) fn open_folder(path: &std::path::Path) {
    for (prog, args) in [("xdg-open", vec![]), ("gio", vec!["open"])] {
        let mut cmd = std::process::Command::new(prog);
        cmd.args(args).arg(path);
        if spawn_detached(cmd) {
            return;
        }
    }
}

pub(crate) fn load_ui_icon(
    ctx: &egui::Context,
    bytes: &[u8],
    crop_bottom: f32,
    name: &str,
) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    let keep_h = ((h as f32 * (1.0 - crop_bottom)) as u32).max(1);
    // Estilo viejo (fondo blanco opaco): el blanco es fondo -> transparente.
    // Estilo nuevo (fondo ya transparente): se conserva tal cual.
    let corners = [
        img.get_pixel(0, 0),
        img.get_pixel(w - 1, 0),
        img.get_pixel(0, keep_h - 1),
        img.get_pixel(w - 1, keep_h - 1),
    ];
    let old_style = corners
        .iter()
        .filter(|p| {
            let a = p.0;
            a[3] > 128 && a[0] > 235 && a[1] > 235 && a[2] > 235
        })
        .count()
        >= 3;
    let mut buf = Vec::with_capacity((w * keep_h * 4) as usize);
    for y in 0..keep_h {
        for x in 0..w {
            let p = img.get_pixel(x, y).0;
            if !old_style {
                buf.extend_from_slice(&p);
            } else if p[0] > 235 && p[1] > 235 && p[2] > 235 {
                buf.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                // Icono en blanco puro, conserva el alfa original (antialias).
                buf.extend_from_slice(&[255, 255, 255, p[3]]);
            }
        }
    }
    let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, keep_h as usize], &buf);
    Some(ctx.load_texture(name, color, egui::TextureOptions::LINEAR))
}

pub(crate) fn load_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .unwrap_or_else(|_| egui::IconData::default())
}
